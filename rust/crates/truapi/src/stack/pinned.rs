//! The fields no other copy of a stack's descriptor may change.
//!
//! [`Pinned`] is read from the copy the build bundles, or for a stack the
//! build ships no copy of from the first copy the core held.
//! [`Pinned::refuse_change`] checks stored and fetched copies against it, and
//! [`Pinned::keep_first_light_specs`] gives a copy the core runs the first
//! copy's light specs.

use std::collections::BTreeMap;

use trinity_stack::{Asset, Descriptor};

use super::{ReservedValuesPolicy, StackError};

/// A stack's first copy, as the copy whose pinned fields every later copy
/// must leave as they are.
///
/// For a stack its build bundles, the first copy ships in the build, so a
/// copy signed with a stolen key cannot move the stack off these values. For
/// one it imports, the first copy the core held pins them. The TLD is pinned
/// on every stack because accounts derive under it.
///
/// A stack its build allows reserved values pins more, and runs its first
/// copy's light specs, as [`ReservedValuesPolicy`] describes.
#[derive(Clone)]
pub struct Pinned {
	first_copy: Descriptor,
}

impl Pinned {
	/// What `first_copy` pins: the copy the build ships, or the first copy the
	/// core held of a stack the build ships no copy of.
	pub fn new(first_copy: &Descriptor) -> Self {
		Self { first_copy: first_copy.clone() }
	}

	/// Checks that `copy` leaves every pinned field as the first copy has it.
	///
	/// `reserved_values` is the build's policy, which decides whether the
	/// stack pins more than its TLD. Fails with
	/// [`StackError::PinnedFieldChanged`] naming the first field that differs.
	pub fn refuse_change(
		&self,
		copy: &Descriptor,
		reserved_values: &ReservedValuesPolicy,
	) -> Result<(), StackError> {
		if copy.tld != self.first_copy.tld {
			return Err(StackError::PinnedFieldChanged { field: "tld" });
		}
		if !reserved_values.allowed {
			return Ok(());
		}
		match self.changed_reserved_field(copy) {
			Some(field) => Err(StackError::PinnedFieldChanged { field }),
			None => Ok(()),
		}
	}

	/// `copy` with the light spec the first copy names for each chain.
	///
	/// A chain the first copy names no light spec for gets none. Only a stack
	/// `reserved_values` allows reserved values is changed: any other stack
	/// runs `copy` as it is.
	///
	/// A light spec decides which chain a light client follows. The relay's
	/// carries the sync checkpoint. A parachain's names the para id to follow
	/// on that relay, and a light client cannot check that chain against the
	/// genesis hash the descriptor pins. An operator publishes fresher specs
	/// from time to time, so a copy that names another is not refused: the
	/// core keeps the first copy's specs and takes the rest of the copy.
	pub fn keep_first_light_specs(
		&self,
		mut copy: Descriptor,
		reserved_values: &ReservedValuesPolicy,
	) -> Descriptor {
		if !reserved_values.allowed {
			return copy;
		}
		for chain in &mut copy.chains {
			let first = self.first_copy.chain(&chain.role);
			chain.light_spec = first.and_then(|first| first.light_spec.clone());
		}
		copy
	}

	/// The first field a stack allowed reserved values pins besides its TLD
	/// that `copy` changes, or `None` when it changes none.
	fn changed_reserved_field(&self, copy: &Descriptor) -> Option<&'static str> {
		let first_copy = &self.first_copy;
		[
			("the chain roles", !has_same_roles(first_copy, copy)),
			("a chain's genesisHash", !has_same_genesis_hashes(first_copy, copy)),
			("assets", assets_by_role(first_copy) != assets_by_role(copy)),
			(
				"contracts",
				non_empty(first_copy.contracts.as_ref()) != non_empty(copy.contracts.as_ref()),
			),
			("dotns", non_empty(first_copy.dotns.as_ref()) != non_empty(copy.dotns.as_ref())),
			("coinage", first_copy.coinage != copy.coinage),
		]
		.into_iter()
		.find_map(|(field, changed)| changed.then_some(field))
	}
}

/// Whether `copy` names the chain roles `first_copy` names, no more and
/// no fewer. A descriptor names each role once.
fn has_same_roles(first_copy: &Descriptor, copy: &Descriptor) -> bool {
	first_copy.chains.len() == copy.chains.len() &&
		first_copy.chains.iter().all(|chain| copy.chain(&chain.role).is_some())
}

/// Whether every role both copies name has the same genesis hash in both. A
/// descriptor writes a hash in one way, as lowercase hex, so equal hashes
/// are equal strings.
fn has_same_genesis_hashes(first_copy: &Descriptor, copy: &Descriptor) -> bool {
	first_copy.chains.iter().all(|chain| {
		copy.chain(&chain.role)
			.is_none_or(|other| other.genesis_hash == chain.genesis_hash)
	})
}

/// The descriptor's `assets` by role, empty when it names none. A descriptor
/// names each asset role once, so the order it lists them in says nothing.
fn assets_by_role(descriptor: &Descriptor) -> BTreeMap<&str, &Asset> {
	descriptor
		.assets
		.iter()
		.flatten()
		.map(|asset| (asset.role.as_str(), asset))
		.collect()
}

/// `map`, or `None` when it has no entries: `{}` names no more than a map
/// left out.
fn non_empty(map: Option<&BTreeMap<String, String>>) -> Option<&BTreeMap<String, String>> {
	map.filter(|map| !map.is_empty())
}

#[cfg(test)]
mod tests;
