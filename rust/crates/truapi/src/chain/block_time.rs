//! The time that a block carries.

use subxt::{
	storage::{DynamicAddress, dynamic},
	utils::H256,
};

use super::{StorageWatchError, WatchedStorage};
use crate::chain_runtime::RuntimeFailure;

/// A block and the time that it carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimedBlock {
	/// The block's hash.
	pub hash: H256,
	/// Its time, in Unix seconds.
	pub time: u64,
}

/// The `Timestamp::Now` entry, the time of a block in Unix milliseconds.
pub fn timestamp_now_entry() -> DynamicAddress<(), u64> {
	dynamic("Timestamp", "Now")
}

/// The time of the block `at` on the chain with `genesis`, in Unix seconds.
pub async fn read_block_time(
	storage: &(dyn WatchedStorage + 'static),
	genesis: H256,
	at: H256,
) -> Result<u64, StorageWatchError> {
	let stored = storage.read_entries_at(genesis, at, &timestamp_now_entry(), &[()]).await?;
	let milliseconds = stored.into_iter().flatten().next().ok_or_else(|| {
		let reason = format!("Timestamp::Now is absent at {at:?}, expected the time of the block");
		RuntimeFailure::host_failure("block_time", reason)
	})?;
	Ok(milliseconds / 1000)
}
