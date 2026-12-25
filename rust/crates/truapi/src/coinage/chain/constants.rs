//! The coinage pallet's constants that the layer reads, typed as the runtime
//! declares them.

use subxt::constants::{DynamicAddress, dynamic};

use super::PALLET;
use crate::runtime::membership::RingExponent;

/// `Coinage.MinimumExponent`: the smallest legal exponent.
pub fn minimum_exponent_constant() -> DynamicAddress<i8> {
	dynamic(PALLET, "MinimumExponent")
}

/// `Coinage.MaximumExponent`: the largest legal exponent.
pub fn maximum_exponent_constant() -> DynamicAddress<i8> {
	dynamic(PALLET, "MaximumExponent")
}

/// `Coinage.MaxSplitOutputs`: the most coins one split, or one unload's reload,
/// may create.
pub fn max_split_outputs_constant() -> DynamicAddress<u32> {
	dynamic(PALLET, "MaxSplitOutputs")
}

/// `Coinage.MaxConsolidation`: the most entries one unload may present.
pub fn max_consolidation_constant() -> DynamicAddress<u32> {
	dynamic(PALLET, "MaxConsolidation")
}

/// `Coinage.MaxBatchUnpaidLoad`: the most entries one unpaid load may create.
pub fn max_batch_unpaid_load_constant() -> DynamicAddress<u32> {
	dynamic(PALLET, "MaxBatchUnpaidLoad")
}

/// `Coinage.RecyclerRingExponent`: the size of a recycler ring.
pub fn recycler_ring_exponent_constant() -> DynamicAddress<RingExponent> {
	dynamic(PALLET, "RecyclerRingExponent")
}

/// `Coinage.UnloadTokenTimePeriodPeopleLitePeople`: the length of one
/// free-token period, in seconds.
pub fn token_period_constant() -> DynamicAddress<u64> {
	dynamic(PALLET, "UnloadTokenTimePeriodPeopleLitePeople")
}

/// `Coinage.CoinFailureLockPeriod`: the base of a coin's lock after a failed
/// dispatch, in seconds.
pub fn coin_failure_lock_period_constant() -> DynamicAddress<u64> {
	dynamic(PALLET, "CoinFailureLockPeriod")
}
