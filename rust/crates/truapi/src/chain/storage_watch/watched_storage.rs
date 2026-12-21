//! [`WatchedStorage`]: changes to raw storage keys, as of one head after
//! another.

use futures::stream::BoxStream;
use subxt::{ArcMetadata, utils::H256};

use super::{StorageSnapshot, WatchedHead};
use std::sync::Arc;

use crate::{chain::HashAndNumber, chain_runtime::RuntimeFailure, time::Timer};

/// The runtime at one block: its versions, and the metadata that encodes and
/// decodes for it.
#[derive(Clone, Debug)]
pub struct RuntimeAtBlock {
	/// The block.
	pub at: HashAndNumber,
	/// The runtime's spec version.
	pub spec_version: u32,
	/// The runtime's transaction version.
	pub transaction_version: u32,
	/// The runtime's metadata.
	pub metadata: ArcMetadata,
}

/// A value read at one block, with the metadata of the runtime it was read
/// under, which decodes it.
#[derive(Clone, Debug)]
pub struct DecodableAtBlock<T> {
	/// Block the value was read at.
	pub at: HashAndNumber,
	/// Metadata of the runtime the value was read under.
	pub metadata: ArcMetadata,
	/// What was read.
	pub value: T,
}

impl<T> DecodableAtBlock<T> {
	/// `f` of the value, at the same block and under the same metadata.
	pub fn map_value<U>(self, f: impl FnOnce(T) -> U) -> DecodableAtBlock<U> {
		DecodableAtBlock { at: self.at, metadata: self.metadata, value: f(self.value) }
	}
}

/// The position of each changed key among the watched keys, and its new
/// value, `None` when absent.
pub type RawStorageChanges = DecodableAtBlock<Vec<(usize, Option<Vec<u8>>)>>;

/// Storage of a chain by raw key: watched head after head, or read once at a
/// block.
#[async_trait::async_trait]
pub trait WatchedStorage: Send + Sync {
	/// The runtime at the current finalized head, whose metadata encodes the
	/// watched keys before the watch starts.
	async fn runtime_at_finalized_head(
		&self,
		genesis: H256,
	) -> Result<RuntimeAtBlock, RuntimeFailure>;

	/// The runtime at the block `at`, for work that must use the runtime of
	/// one known block.
	async fn runtime_at(
		&self,
		genesis: H256,
		at: HashAndNumber,
	) -> Result<RuntimeAtBlock, RuntimeFailure>;

	/// Changes to `keys` at `head`. The first item holds every key; each later
	/// one holds the keys whose value changed since the item before. A failed
	/// read is an `Err` item, never an absent value, and the watch goes on.
	async fn watch_raw_key_changes(
		&self,
		genesis: H256,
		head: WatchedHead,
		keys: Vec<Vec<u8>>,
	) -> Result<BoxStream<'static, Result<RawStorageChanges, RuntimeFailure>>, RuntimeFailure>;

	/// Every one of `keys` at the block `at`, `None` where an entry is absent.
	async fn read_raw_keys_at(
		&self,
		genesis: H256,
		at: H256,
		keys: Vec<Vec<u8>>,
	) -> Result<StorageSnapshot, RuntimeFailure>;

	/// The clock a watch waits on between attempts to start.
	fn timer(&self) -> Arc<dyn Timer>;
}
