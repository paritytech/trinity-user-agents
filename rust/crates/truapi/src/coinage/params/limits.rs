//! The limits that the coinage pallet publishes as constants.

use core::time::Duration;

use super::{PalletConstants, UnsupportedRuntime};
use crate::coinage::{Exponent, chain};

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
	/// The exponent of a recycler ring's size.
	pub ring_exponent: u8,
	/// The length of one free-token period.
	pub token_period: Duration,
	/// The lock after a coin's first failed dispatch.
	pub lock_period: Duration,
}

impl PalletLimits {
	/// Reads the limits from `constants` and checks the relations between them
	/// (invariant 3).
	pub fn read(constants: &PalletConstants<'_>) -> Result<Self, UnsupportedRuntime> {
		check_smallest_exponent(constants.number(chain::MINIMUM_EXPONENT)?)?;
		let largest_exponent = read_largest_exponent(constants)?;
		let max_split_outputs = constants.count(chain::MAX_SPLIT_OUTPUTS)?;
		check_split_outputs(max_split_outputs, largest_exponent)?;
		let ring_exponent = constants.ring_exponent(chain::RECYCLER_RING_EXPONENT)?;
		let max_consolidation = constants.count(chain::MAX_CONSOLIDATION)?;
		Ok(Self {
			largest_exponent,
			max_split_outputs,
			max_unload_entries: max_consolidation.min(ring_size(ring_exponent)),
			max_load_entries: constants.count(chain::MAX_BATCH_UNPAID_LOAD)?,
			ring_exponent,
			token_period: constants.duration(chain::TOKEN_PERIOD)?,
			lock_period: constants.duration(chain::COIN_FAILURE_LOCK_PERIOD)?,
		})
	}
}

/// How many members a full ring of `ring_exponent` holds.
pub fn ring_size(ring_exponent: u8) -> u32 {
	(1u32 << ring_exponent) - 257
}

fn read_largest_exponent(constants: &PalletConstants<'_>) -> Result<Exponent, UnsupportedRuntime> {
	let largest = constants.number(chain::MAXIMUM_EXPONENT)?;
	u8::try_from(largest).ok().and_then(Exponent::new).ok_or_else(|| {
		UnsupportedRuntime::new(format!("the largest legal exponent is {largest}, not 0 to 63"))
	})
}

/// Checks that a coin of one cent, which has exponent 0, is legal.
fn check_smallest_exponent(smallest: i128) -> Result<(), UnsupportedRuntime> {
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
