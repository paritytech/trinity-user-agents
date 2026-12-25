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
		let largest_exponent = read_largest_exponent(constants)?;
		let max_split_outputs = read_max_split_outputs(constants, largest_exponent)?;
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

/// The largest legal exponent, once the smallest one is known to be at most 0.
fn read_largest_exponent(constants: &PalletConstants<'_>) -> Result<Exponent, UnsupportedRuntime> {
	let smallest = constants.number(chain::MINIMUM_EXPONENT)?;
	let largest = constants.number(chain::MAXIMUM_EXPONENT)?;
	if smallest > 0 {
		return Err(UnsupportedRuntime::new("the smallest legal exponent is above 0"));
	}
	u8::try_from(largest)
		.ok()
		.and_then(Exponent::new)
		.ok_or_else(|| UnsupportedRuntime::new("the largest legal exponent is out of range"))
}

/// The most coins one split may create, which has to exceed the exponent range.
///
/// The pallet caps a reload with the same constant, so this check also gives
/// the reload a cap of at least the number of legal exponents.
fn read_max_split_outputs(
	constants: &PalletConstants<'_>,
	largest_exponent: Exponent,
) -> Result<u32, UnsupportedRuntime> {
	let max_split_outputs = constants.count(chain::MAX_SPLIT_OUTPUTS)?;
	if max_split_outputs <= u32::from(largest_exponent.get()) {
		return Err(UnsupportedRuntime::new(
			"the per-split output cap does not exceed the exponent range",
		));
	}
	Ok(max_split_outputs)
}
