//! Which copies of a stack's descriptor the core runs.
//!
//! A [`HeldCopy`] is a copy that passed [`CopyRules`]. Start, fetch and the
//! record store all ask the same rules, so they agree on which copies count.

use std::collections::BTreeMap;

use trinity_stack::{Descriptor, Pointer, Refresh, StackReader, Verified, open};

use super::{
	ReservedValuesPolicy, Stack, StackError, host_chain::HostChain, pinned::Pinned,
	services::NamedServices,
};

/// One verified copy of the descriptor, and the stack it names.
pub struct HeldCopy {
	/// The copy's descriptor.
	pub descriptor: Descriptor,
	/// The stack the descriptor names.
	pub stack: Stack,
	/// The services this copy names, with what it lacks taken from the
	/// bundled copy when the build ships one.
	pub services: NamedServices,
	/// The ids the build config gives chains by role, as
	/// [`BuildConfig::chain_ids`](super::BuildConfig::chain_ids) says. Empty
	/// without a build config, as for a stack its build ships no copy of.
	pub chain_ids: BTreeMap<String, String>,
}

impl HeldCopy {
	/// Whether the core can switch to `newer` while it runs: nothing it built
	/// its services from differs, the generation included, so the chains it
	/// uses did not restart. The [`StackServices`](super::StackServices) a
	/// host's own features took at launch stay the same apart from their
	/// chains and payment asset: `newer` may move a chain's endpoints, add,
	/// drop or restart a chain other than the relay, Asset Hub, People and
	/// Bulletin, or change the payment asset.
	pub fn runs_as(&self, newer: &Self) -> bool {
		self.stack == newer.stack && self.services == newer.services
	}

	/// The chains of this copy as a host's own features keep them.
	pub fn host_chains(&self) -> Vec<HostChain> {
		HostChain::of_stack(self.stack.id(), &self.descriptor, &self.chain_ids)
	}
}

/// What a copy must pass before the core runs it.
///
/// It verifies under the stack's pointer, names a stack the core can run,
/// and keeps the pinned fields. On a stack allowed reserved values the copy
/// the core holds keeps the first copy's light specs.
#[derive(Clone)]
pub struct CopyRules {
	pointer: Pointer,
	reserved_values: ReservedValuesPolicy,
	pinned: Pinned,
	/// What the bundled copy names, which fills what a held copy lacks.
	/// `None` for a stack its build ships no copy of.
	bundled_services: Option<NamedServices>,
	chain_ids: BTreeMap<String, String>,
}

impl CopyRules {
	/// The rules for `pointer`'s stack, pinned to `bundled`, the copy the
	/// build ships, under `reserved_values`, the build's policy, already
	/// checked. Each copy held keeps its chains under `chain_ids`.
	///
	/// Fails when `bundled` does not verify under the pointer or is not a
	/// stack the core can run under `reserved_values`, even when a newer stored
	/// copy exists.
	pub fn new(
		pointer: Pointer,
		bundled: &[u8],
		reserved_values: ReservedValuesPolicy,
		chain_ids: BTreeMap<String, String>,
	) -> Result<Self, StackError> {
		let bundled = open(bundled, &pointer).map_err(StackError::Descriptor)?;
		Stack::from_descriptor(pointer.stack_id(), &bundled.descriptor, &reserved_values)?;
		Ok(Self {
			bundled_services: Some(NamedServices::from(&bundled.descriptor)),
			chain_ids,
			..Self::pinned_to(pointer, &bundled.descriptor, reserved_values)
		})
	}

	/// The rules for `pointer`'s stack, pinned to `first`, the copy the core
	/// first held of a stack its build ships no copy of, under
	/// `reserved_values`, a policy already checked.
	///
	/// Checks nothing: [`Self::hold`] refuses `first` when the core cannot
	/// run it.
	pub fn pinned_to(
		pointer: Pointer,
		first: &Descriptor,
		reserved_values: ReservedValuesPolicy,
	) -> Self {
		Self {
			pointer,
			reserved_values,
			pinned: Pinned::new(first),
			bundled_services: None,
			chain_ids: BTreeMap::new(),
		}
	}

	/// The stack's pointer.
	pub fn pointer(&self) -> &Pointer {
		&self.pointer
	}

	/// Checks `verified`, a copy already verified under the pointer.
	///
	/// Fails with the rule it breaks.
	pub fn hold(&self, verified: Verified) -> Result<HeldCopy, StackError> {
		let stack = Stack::from_descriptor(
			self.pointer.stack_id(),
			&verified.descriptor,
			&self.reserved_values,
		)?;
		self.pinned.refuse_change(&verified.descriptor, &self.reserved_values)?;
		let descriptor =
			self.pinned.keep_first_light_specs(verified.descriptor, &self.reserved_values);
		let named = NamedServices::from(&descriptor);
		let services = match &self.bundled_services {
			Some(bundled) => named.filled_from(bundled),
			None => named,
		};
		Ok(HeldCopy { descriptor, stack, services, chain_ids: self.chain_ids.clone() })
	}

	/// The copy in `record`, a record from the stack's store.
	///
	/// `None` when the record does not read or its copy does not verify under
	/// the pointer. Fails like [`Self::hold`] when the core refuses the copy.
	pub fn stored_copy(&self, record: &[u8]) -> Result<Option<HeldCopy>, StackError> {
		let mut reader = StackReader::new(Refresh::Never);
		reader.load(&self.pointer, None, Some(record)).map_err(StackError::Descriptor)?;
		let stored = reader.get(&self.pointer, 0).current;
		stored.map(|stored| self.hold(stored.stack)).transpose()
	}
}
