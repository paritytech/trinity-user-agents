//! The time that a block carries.

use subxt::storage::{DynamicAddress, dynamic};

/// The `Timestamp::Now` entry, the time of a block in Unix milliseconds.
pub fn timestamp_now_entry() -> DynamicAddress<(), u64> {
	dynamic("Timestamp", "Now")
}
