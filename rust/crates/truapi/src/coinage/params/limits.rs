//! The limits that the coinage pallet publishes as constants.

use core::time::Duration;

use subxt::{
	Metadata,
	constants::{Address, DynamicAddress},
	ext::{frame_decode::constants::decode_constant, scale_decode::IntoVisitor},
};

use super::UnsupportedRuntime;
use crate::{
	coinage::{
		Exponent,
		chain::constants::{
			coin_failure_lock_period_constant, max_batch_unpaid_load_constant,
			max_consolidation_constant, max_split_outputs_constant, maximum_exponent_constant,
			minimum_exponent_constant, recycler_ring_exponent_constant, token_period_constant,
		},
	},
	runtime::membership::RingExponent,
};

/// The pallet's limits, checked against each other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PalletLimits {
	/// The largest legal exponent.
	pub largest_exponent: Exponent,
	/// The most coins one split, or one unload's reload, may create.
	pub max_split_outputs: u32,
	/// The most entries one unload may present.
	pub max_unload_entries: u32,
	/// The most entries one load from the external asset may create.
	pub max_load_entries: u32,
	/// The size class of a recycler ring.
	pub ring_exponent: RingExponent,
	/// The length of one free-token period.
	pub token_period: Duration,
	/// The lock after a coin's first failed dispatch.
	pub lock_period: Duration,
}

impl PalletLimits {
	/// Reads the limits from the constants of `runtime` and checks the relations
	/// between them (invariant 3).
	pub fn read(runtime: &Metadata) -> Result<Self, UnsupportedRuntime> {
		check_smallest_exponent(read_constant(runtime, minimum_exponent_constant())?)?;
		let largest_exponent = read_largest_exponent(runtime)?;
		let max_split_outputs = read_constant(runtime, max_split_outputs_constant())?;
		check_split_outputs(max_split_outputs, largest_exponent)?;
		let ring_exponent = read_constant(runtime, recycler_ring_exponent_constant())?;
		let max_consolidation = read_constant(runtime, max_consolidation_constant())?;
		Ok(Self {
			largest_exponent,
			max_split_outputs,
			max_unload_entries: max_consolidation.min(ring_exponent.ring_capacity()),
			max_load_entries: read_constant(runtime, max_batch_unpaid_load_constant())?,
			ring_exponent,
			token_period: read_seconds(runtime, token_period_constant())?,
			lock_period: read_seconds(runtime, coin_failure_lock_period_constant())?,
		})
	}
}

/// The value of the constant at `address` in `runtime`.
fn read_constant<Constant: Address>(
	runtime: &Metadata,
	address: Constant,
) -> Result<Constant::Target, UnsupportedRuntime> {
	let (pallet, name) = (address.pallet_name(), address.constant_name());
	let visitor = Constant::Target::into_visitor();
	decode_constant(pallet, name, runtime, runtime.types(), visitor)
		.map_err(|error| UnsupportedRuntime::new(format!("constant {name}: {error}")))
}

/// The constant at `address` in `runtime`, which is a time in seconds.
fn read_seconds(
	runtime: &Metadata,
	address: DynamicAddress<u64>,
) -> Result<Duration, UnsupportedRuntime> {
	read_constant(runtime, address).map(Duration::from_secs)
}

fn read_largest_exponent(runtime: &Metadata) -> Result<Exponent, UnsupportedRuntime> {
	let largest = read_constant(runtime, maximum_exponent_constant())?;
	u8::try_from(largest).ok().and_then(Exponent::new).ok_or_else(|| {
		UnsupportedRuntime::new(format!("the largest legal exponent is {largest}, not 0 to 63"))
	})
}

/// Checks that a coin of one cent, which has exponent 0, is legal.
fn check_smallest_exponent(smallest: i8) -> Result<(), UnsupportedRuntime> {
	if smallest > 0 {
		let check = format!("the smallest legal exponent is {smallest}, which is above 0");
		return Err(UnsupportedRuntime::new(check));
	}
	Ok(())
}

/// Checks that the per-split output cap exceeds the exponent range.
///
/// The pallet caps a reload with the same constant, so this check also gives
/// the reload a cap of at least the number of legal exponents.
fn check_split_outputs(
	max_split_outputs: u32,
	largest_exponent: Exponent,
) -> Result<(), UnsupportedRuntime> {
	let largest = largest_exponent.get();
	if max_split_outputs <= u32::from(largest) {
		return Err(UnsupportedRuntime::new(format!(
			"the per-split output cap is {max_split_outputs}, not above the largest exponent {largest}"
		)));
	}
	Ok(())
}
