//! Which copies of a stack's descriptor the core runs.
//!
//! A [`HeldCopy`] is a copy that passed [`CopyRules`]. Start, fetch and the
//! record store all ask the same rules, so they agree on which copies count.
//! A fetch for a stack a native host imported asks one more: the copy has to
//! name every service, and the payment asset, the host needs.

use trinity_stack::{Descriptor, Pointer, Refresh, StackReader, Verified, open};

#[cfg(not(target_arch = "wasm32"))]
use super::StackServices;
use super::{
	PaymentAssetIds, ReservedValuesPolicy, Stack, StackError, host_chain::HostChain,
	pinned::Pinned, services::NamedServices,
};

/// One verified copy of the descriptor, and the stack it names.
pub struct HeldCopy {
	/// The copy's descriptor.
	pub descriptor: Descriptor,
	/// The stack the descriptor names.
	pub stack: Stack,
	/// The services this copy names, filled from the bundled copy when the
	/// build ships one.
	pub services: NamedServices,
	/// The ids the build's apps keep its payment asset under.
	pub payment_asset_ids: PaymentAssetIds,
}

impl HeldCopy {
	/// Whether the core can switch to `newer` while it runs: nothing it built
	/// its services from differs, generation included, so its chains did not
	/// restart.
	/// [`StackStatus::restart_required`](super::StackStatus::restart_required)
	/// says what such a copy may still change.
	pub fn runs_as(&self, newer: &Self) -> bool {
		self.stack == newer.stack && self.services == newer.services
	}

	/// The chains of this copy as a host's own features keep them.
	pub fn host_chains(&self) -> Vec<HostChain> {
		HostChain::of_stack(self.stack.id(), &self.descriptor)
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
	/// What the bundled copy names, to fill what a held copy lacks. `None` when
	/// the build ships no copy.
	bundled_services: Option<NamedServices>,
	payment_asset_ids: PaymentAssetIds,
}

impl CopyRules {
	/// The rules for `pointer`'s stack, pinned to `bundled`, the copy the
	/// build ships, under `reserved_values`, the build's policy, already
	/// checked. Each copy held keeps its payment asset under
	/// `payment_asset_ids`.
	///
	/// Fails when `bundled` does not verify under the pointer or is not a
	/// stack the core can run under `reserved_values`, even when a newer stored
	/// copy exists.
	pub fn new(
		pointer: Pointer,
		bundled: &[u8],
		reserved_values: ReservedValuesPolicy,
		payment_asset_ids: PaymentAssetIds,
	) -> Result<Self, StackError> {
		let bundled = open(bundled, &pointer).map_err(StackError::Descriptor)?;
		Stack::from_descriptor(pointer.stack_id(), &bundled.descriptor, &reserved_values)?;
		Ok(Self {
			bundled_services: Some(NamedServices::from(&bundled.descriptor)),
			..Self::pinned_to(pointer, &bundled.descriptor, reserved_values, payment_asset_ids)
		})
	}

	/// The rules for a stack its build ships no copy of, pinned to `first`.
	///
	/// `first` is the copy of `pointer`'s stack the core held first, and
	/// `reserved_values` a policy already checked. Each copy held keeps its
	/// payment asset under `payment_asset_ids`.
	///
	/// Checks nothing: [`Self::hold`] refuses `first` when the core cannot run
	/// it.
	pub fn pinned_to(
		pointer: Pointer,
		first: &Descriptor,
		reserved_values: ReservedValuesPolicy,
		payment_asset_ids: PaymentAssetIds,
	) -> Self {
		Self {
			pointer,
			reserved_values,
			pinned: Pinned::new(first),
			bundled_services: None,
			payment_asset_ids,
		}
	}

	/// The stack's pointer.
	pub fn pointer(&self) -> &Pointer {
		&self.pointer
	}

	/// The [`StackServices`] of `copy`, a copy [`Self::hold`] gave.
	///
	/// Fails with [`StackError::MissingService`] for one `copy` lacks. When the
	/// build ships no copy of the stack but keeps payment assets under ids of
	/// its own, that includes a payment asset. `truapi-host stack verify
	/// --config` checks that the copy a build ships has one.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn launch_services(&self, copy: &HeldCopy) -> Result<StackServices, StackError> {
		let services = StackServices::try_from(copy)?;
		let pays_in_nothing =
			services.payment_asset.is_none() && !self.payment_asset_ids.by_role().is_empty();
		if self.bundled_services.is_none() && pays_in_nothing {
			return Err(StackError::MissingService { service: "payment asset the app can use" });
		}
		Ok(services)
	}

	/// Checks `verified`, a copy already verified under the pointer.
	///
	/// Fails with the rule it breaks.
	pub fn hold(&self, verified: Verified) -> Result<HeldCopy, StackError> {
		let stack =
			Stack::read_through(&self.pointer, &verified.descriptor, &self.reserved_values)?;
		self.pinned.refuse_change(&verified.descriptor, &self.reserved_values)?;
		let descriptor =
			self.pinned.keep_first_light_specs(verified.descriptor, &self.reserved_values);
		let named = NamedServices::from(&descriptor);
		let services = match &self.bundled_services {
			Some(bundled) => named.filled_from(bundled),
			None => named,
		};
		Ok(HeldCopy {
			descriptor,
			stack,
			services,
			payment_asset_ids: self.payment_asset_ids.clone(),
		})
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
