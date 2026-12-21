//! [`WatchedStorage`] for `ChainRuntime`, over the follow hub.
//!
//! A watch follows the hub's heads of its kind, reads every key on a lease
//! of each one with the metadata of its runtime, and turns the snapshots into
//! changes. One read runs at a time, and the heads that arrive during it
//! collapse into the newest. A block the hub does not pin is read with one
//! `state_queryStorageAt` call on the legacy connection. That answer gives an
//! absent entry as an explicit null, and a key it leaves out is an error
//! rather than an absent value.

use core::future::ready;
use std::{collections::HashMap, sync::Arc};

use futures::stream::{BoxStream, StreamExt};
use parity_scale_codec::Decode;
use subxt::utils::H256;
use subxt_rpcs::methods::legacy::StorageChangeSet;

use super::{failure, numbered};
use crate::{
	chain::{
		ChainHeads, DecodableAtBlock, HashAndNumber, RawStorageChanges, RuntimeAtBlock,
		WatchedHead, WatchedStorage,
		storage_watch::{StorageSnapshot, diffed},
	},
	chain_runtime::{ChainRuntime, Lease, RuntimeFailure},
	time::{RealTimer, Timer},
};

const RUNTIME_AT: &str = "storage_runtime_at";
const STORAGE_WATCH: &str = "storage_watch";
const READ_KEYS_AT: &str = "storage_read_keys_at";

/// Most heads collected while one read runs. Only the newest is read.
const MAX_SKIPPED_HEADS: usize = 64;

type RawChangeStream = BoxStream<'static, Result<RawStorageChanges, RuntimeFailure>>;

/// The start of what `Core_version` answers, up to the versions a build signs.
#[derive(Decode)]
struct RuntimeVersion {
	_spec_name: String,
	_impl_name: String,
	_authoring_version: u32,
	spec_version: u32,
	_impl_version: u32,
	_apis: Vec<([u8; 8], u32)>,
	transaction_version: u32,
}

#[async_trait::async_trait]
impl WatchedStorage for ChainRuntime {
	async fn runtime_at_finalized_head(
		&self,
		genesis: H256,
	) -> Result<RuntimeAtBlock, RuntimeFailure> {
		let finalized = ChainHeads::finalized_block(self, genesis).await?;
		self.runtime_at(genesis, finalized).await
	}

	async fn runtime_at(
		&self,
		genesis: H256,
		at: HashAndNumber,
	) -> Result<RuntimeAtBlock, RuntimeFailure> {
		let pinned = |lease: Lease| async move {
			let version = lease.call("Core_version", &[]).await?;
			Ok((version, lease.metadata().await?))
		};
		let read = self.on_lease(genesis, at.hash, None, RUNTIME_AT, pinned).await?;
		let Some((version, metadata)) = read else {
			return self.unpinned_runtime_at(genesis, at, RUNTIME_AT).await;
		};
		let RuntimeVersion { spec_version, transaction_version, .. } =
			RuntimeVersion::decode(&mut &version[..]).map_err(|error| {
				RuntimeFailure::host_failure(RUNTIME_AT, format!("undecodable version: {error}"))
			})?;
		Ok(RuntimeAtBlock { at, spec_version, transaction_version, metadata })
	}

	async fn watch_raw_key_changes(
		&self,
		genesis: H256,
		head: WatchedHead,
		keys: Vec<Vec<u8>>,
	) -> Result<RawChangeStream, RuntimeFailure> {
		let hub = self.follow_hub(genesis).await?;
		// A chain that cannot be reached fails the call.
		hub.finalized().await.map_err(|error| error.into_failure(STORAGE_WATCH))?;
		let chain = self.clone();
		let snapshots = consume_latest(hub.heads(head)).then(move |at| {
			let (chain, keys) = (chain.clone(), keys.clone());
			async move { chain.read_raw_keys_at(genesis, at.hash, keys).await }
		});
		Ok(diffed(snapshots.boxed()))
	}

	async fn read_raw_keys_at(
		&self,
		genesis: H256,
		at: H256,
		keys: Vec<Vec<u8>>,
	) -> Result<StorageSnapshot, RuntimeFailure> {
		let pinned = |lease: Lease| {
			let keys = keys.clone();
			async move {
				let value = lease.storage(keys).await?;
				Ok(DecodableAtBlock { at: lease.block(), metadata: lease.metadata().await?, value })
			}
		};
		if let Some(snapshot) = self.on_lease(genesis, at, None, READ_KEYS_AT, pinned).await? {
			return Ok(snapshot);
		}
		let legacy = self.legacy(genesis).await?;
		let at = numbered(&legacy, at, READ_KEYS_AT).await?;
		let answered = legacy
			.methods
			.state_query_storage_at(keys.iter().map(Vec::as_slice), Some(at.hash))
			.await
			.map_err(|error| failure(READ_KEYS_AT, error))?;
		let value = all_keys_answered_or_err(&keys, &group_values_by_key(answered), at.hash)?;
		let runtime = self.unpinned_runtime_at(genesis, at, READ_KEYS_AT).await?;
		Ok(DecodableAtBlock { at, metadata: runtime.metadata, value })
	}

	fn timer(&self) -> Arc<dyn Timer> {
		Arc::new(RealTimer)
	}
}

impl ChainRuntime {
	/// The runtime at `at`, a block the hub does not pin, from the legacy
	/// connection.
	async fn unpinned_runtime_at(
		&self,
		genesis: H256,
		at: HashAndNumber,
		method: &'static str,
	) -> Result<RuntimeAtBlock, RuntimeFailure> {
		let client = self.legacy(genesis).await?.client;
		let client = client.at_block_hash_and_number(at.hash, at.number).await;
		let client = client.map_err(|error| failure(method, error))?;
		let (spec_version, transaction_version) =
			(client.spec_version(), client.transaction_version());
		Ok(RuntimeAtBlock { at, spec_version, transaction_version, metadata: client.metadata() })
	}
}

/// `items`, except that items already waiting when the next one is asked for
/// collapse into the newest of them.
fn consume_latest<T: Send + 'static>(items: BoxStream<'static, T>) -> BoxStream<'static, T> {
	items
		.ready_chunks(MAX_SKIPPED_HEADS)
		.filter_map(|waiting| ready(waiting.into_iter().last()))
		.boxed()
}

/// The value the node gave for each key it answered, `None` when absent.
fn group_values_by_key(
	change_sets: impl IntoIterator<Item = StorageChangeSet<H256>>,
) -> HashMap<Vec<u8>, Option<Vec<u8>>> {
	change_sets
		.into_iter()
		.flat_map(|change_set| change_set.changes)
		.map(|(key, value)| (key.0, value.map(|value| value.0)))
		.collect()
}

/// The answer for each of `keys`. A key the node left out is an error, so
/// that it is never mistaken for an absent entry.
fn all_keys_answered_or_err(
	keys: &[Vec<u8>],
	answered: &HashMap<Vec<u8>, Option<Vec<u8>>>,
	at: H256,
) -> Result<Vec<Option<Vec<u8>>>, RuntimeFailure> {
	keys.iter().map(|key| key_answered_or_err(answered, key, at)).collect()
}

fn key_answered_or_err(
	answered: &HashMap<Vec<u8>, Option<Vec<u8>>>,
	key: &[u8],
	at: H256,
) -> Result<Option<Vec<u8>>, RuntimeFailure> {
	answered.get(key).cloned().ok_or_else(|| {
		let key = hex::encode(key);
		RuntimeFailure::host_failure(
			READ_KEYS_AT,
			format!("expected a value or null for key 0x{key} at {at:?}, the node left it out"),
		)
	})
}

#[cfg(test)]
mod tests;
