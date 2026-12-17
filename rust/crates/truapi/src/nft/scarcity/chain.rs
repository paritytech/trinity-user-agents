//! The pallet's storage entries, the values they store, and reading them at
//! one block.

use std::{sync::Arc, vec};

use subxt::{
	ext::scale_decode::DecodeAsType,
	storage::{DynamicAddress, dynamic},
	utils::{AccountId32, H256},
};

use crate::{
	chain::{ChainHeads, HashAndNumber, StorageWatchError, WatchedStorage},
	chain_runtime::RuntimeFailure,
	nft::{HeldItem, ItemKey, TrackedHolding},
};

/// The `Scarcity::NftsByOwner` entry, naming what each account holds.
pub fn nfts_by_owner() -> DynamicAddress<(AccountId32,), ScarcityNft> {
	dynamic("Scarcity", "NftsByOwner")
}

/// The `Scarcity::Instances` entry, naming where each instance is held.
fn instances_entry() -> DynamicAddress<(u64,), InstanceLocation> {
	dynamic("Scarcity", "Instances")
}

/// The `Scarcity::ContractNfts` entry, naming the instances each contract
/// holds, keyed by contract, collection and instance.
fn contract_nfts_entry() -> DynamicAddress<(AccountId32, u32, u64), ScarcityNft> {
	dynamic("Scarcity", "ContractNfts")
}

/// The `Scarcity::Locked` entry, naming the keys a failed transfer locked.
fn locked_entry() -> DynamicAddress<(AccountId32,), ScarcityLock> {
	dynamic("Scarcity", "Locked")
}

/// The `Timestamp::Now` entry, the chain time in milliseconds.
fn timestamp_now_entry() -> DynamicAddress<(), u64> {
	dynamic("Timestamp", "Now")
}

/// What one account holds, decoded from `Scarcity::NftsByOwner` by field
/// name. Every field of the pallet's `Nft` is listed, because a value only
/// decodes whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, DecodeAsType)]
pub struct ScarcityNft {
	/// Global serial of the instance.
	pub instance: u64,
	/// Collection the instance belongs to.
	pub collection: u32,
	/// Item definition within the collection.
	pub item: u32,
	/// Unix seconds at mint.
	pub minted_at: u64,
	/// Unix seconds of the last move.
	pub last_moved: u64,
	/// Revision a transfer must sign. Read fresh when a transfer is built, never
	/// cached.
	pub state_nonce: u64,
	/// Fee-less moves already used.
	pub moves: u16,
}

impl From<ScarcityNft> for HeldItem {
	fn from(nft: ScarcityNft) -> Self {
		HeldItem { collection: nft.collection, item: nft.item, instance: nft.instance }
	}
}

impl From<ScarcityNft> for TrackedHolding {
	fn from(nft: ScarcityNft) -> Self {
		TrackedHolding { item: nft.into(), state_nonce: nft.state_nonce, moves: nft.moves }
	}
}

/// Where an instance is held, decoded from `Scarcity::Instances`.
#[derive(Debug, DecodeAsType)]
enum InstanceLocation {
	/// The purse key holds the instance in `NftsByOwner`.
	Purse(AccountId32),
	/// The contract `holder` holds the instance in `ContractNfts`, under the
	/// instance's collection.
	Contract { holder: AccountId32, collection: u32 },
}

impl InstanceLocation {
	/// The `NftsByOwner` key of a purse location, or `None` for a contract.
	fn nfts_by_owner_key(&self) -> Option<(AccountId32,)> {
		match self {
			Self::Purse(owner) => Some((*owner,)),
			Self::Contract { .. } => None,
		}
	}

	/// The `ContractNfts` key of `instance` at a contract location, or
	/// `None` for a purse.
	fn contract_nfts_key(&self, instance: u64) -> Option<(AccountId32, u32, u64)> {
		match self {
			Self::Contract { holder, collection } => Some((*holder, *collection, instance)),
			Self::Purse(_) => None,
		}
	}
}

/// A lock a failed transfer put on a key, decoded from `Scarcity::Locked`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, DecodeAsType)]
struct ScarcityLock {
	/// Failed transfers so far, which double the lock each time.
	retries: u8,
	/// Chain time, in Unix seconds, at which the lock ends.
	until: u64,
}

/// The locks on some keys, with the chain time they compare against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyLocks {
	/// `Timestamp::Now` at the block, in Unix seconds as the pallet compares
	/// locks.
	pub now: u64,
	/// For each key, the chain time its lock ends at, if it has one.
	pub until: Vec<Option<u64>>,
}

/// Scarcity storage at one block, read fresh from the node.
#[async_trait::async_trait]
pub trait ScarcityChain: Send + Sync {
	/// What each of `keys` holds at `at`.
	async fn nfts_at(
		&self,
		at: H256,
		keys: &[ItemKey],
	) -> Result<Vec<Option<ScarcityNft>>, StorageWatchError>;

	/// Each of `instances` at `at`, as read from the purse key or contract
	/// that holds it, or `None` for an instance nobody holds. Fails when
	/// `Instances` names a holder that does not hold the instance.
	async fn instances_at(
		&self,
		at: H256,
		instances: &[u64],
	) -> Result<Vec<Option<ScarcityNft>>, StorageWatchError>;

	/// The lock on each of `keys` at `at`, and the chain time of `at`.
	async fn locks_at(&self, at: H256, keys: &[ItemKey]) -> Result<KeyLocks, StorageWatchError>;

	/// Where transfers built now stand: the finalized head they are born at and
	/// the best head their state is read at.
	async fn transfer_context(&self) -> Result<TransferContext, StorageWatchError>;
}

/// What a batch of transfers is built against. State is read at the best head,
/// where the tracker sees holdings, so a transfer is never judged on a finalized
/// block that does not hold its NFT yet. Its era is born at the finalized
/// head, which no reorg removes.
#[derive(Clone)]
pub struct TransferContext {
	/// The finalized head, where each transfer's era is born.
	pub birth: HashAndNumber,
	/// The best head, where the state each transfer depends on is read.
	pub best: HashAndNumber,
}

/// [`ScarcityChain`] over the storage and heads of the chain that runs the
/// pallet.
pub struct ScarcityStorage {
	storage: Arc<dyn WatchedStorage>,
	heads: Arc<dyn ChainHeads>,
	genesis: H256,
}

impl ScarcityStorage {
	/// Reads of the pallet on the chain with `genesis`.
	pub fn new(
		storage: Arc<dyn WatchedStorage>,
		heads: Arc<dyn ChainHeads>,
		genesis: H256,
	) -> Self {
		Self { storage, heads, genesis }
	}

	/// Reads, at `at`, the `NftsByOwner` entry of each purse location in
	/// `locations` and the `ContractNfts` entry of each contract location,
	/// where `locations` names where each of `instances` is held.
	async fn read_held_at_locations(
		&self,
		at: H256,
		instances: &[u64],
		locations: &[Option<InstanceLocation>],
	) -> Result<HeldAtLocations, StorageWatchError> {
		let owner_keys = nfts_by_owner_keys(locations);
		let contract_keys = contract_nfts_keys(instances, locations);
		let (owner_entry, contract_entry) = (nfts_by_owner(), contract_nfts_entry());
		let read_purses = self.storage.read_entries_at(self.genesis, at, &owner_entry, &owner_keys);
		let read_contracts =
			self.storage.read_entries_at(self.genesis, at, &contract_entry, &contract_keys);
		let (purses, contracts) = futures::future::try_join(read_purses, read_contracts).await?;
		Ok(HeldAtLocations { purses: purses.into_iter(), contracts: contracts.into_iter() })
	}
}

#[async_trait::async_trait]
impl ScarcityChain for ScarcityStorage {
	async fn nfts_at(
		&self,
		at: H256,
		keys: &[ItemKey],
	) -> Result<Vec<Option<ScarcityNft>>, StorageWatchError> {
		let owners: Vec<_> = keys.iter().map(|key| (AccountId32::from(*key),)).collect();
		self.storage.read_entries_at(self.genesis, at, &nfts_by_owner(), &owners).await
	}

	async fn instances_at(
		&self,
		at: H256,
		instances: &[u64],
	) -> Result<Vec<Option<ScarcityNft>>, StorageWatchError> {
		let keys: Vec<(u64,)> = instances.iter().map(|instance| (*instance,)).collect();
		let locations =
			self.storage.read_entries_at(self.genesis, at, &instances_entry(), &keys).await?;
		let held = self.read_held_at_locations(at, instances, &locations).await?;
		match_held_instances(instances, &locations, held)
	}

	async fn locks_at(&self, at: H256, keys: &[ItemKey]) -> Result<KeyLocks, StorageWatchError> {
		let owners: Vec<_> = keys.iter().map(|key| (AccountId32::from(*key),)).collect();
		let (locks_entry, time_entry) = (locked_entry(), timestamp_now_entry());
		let read_locks = self.storage.read_entries_at(self.genesis, at, &locks_entry, &owners);
		let read_now = self.storage.read_entries_at(self.genesis, at, &time_entry, &[()]);
		let (locks, now) = futures::future::try_join(read_locks, read_now).await?;
		let now_millis = now.into_iter().flatten().next().ok_or_else(|| chain_time_missing(at))?;
		let until = locks.into_iter().map(|lock| lock.map(|lock| lock.until)).collect();
		Ok(KeyLocks { now: now_millis / 1000, until })
	}

	async fn transfer_context(&self) -> Result<TransferContext, StorageWatchError> {
		let heads = self.heads.heads(self.genesis).await?;
		Ok(TransferContext { birth: heads.finalized, best: heads.best })
	}
}

/// The `NftsByOwner` keys of the purse locations in `locations`, in order.
fn nfts_by_owner_keys(locations: &[Option<InstanceLocation>]) -> Vec<(AccountId32,)> {
	locations.iter().flatten().filter_map(InstanceLocation::nfts_by_owner_key).collect()
}

/// The `ContractNfts` keys of the contract locations in `locations`, which
/// name where each of `instances` is held, in order.
fn contract_nfts_keys(
	instances: &[u64],
	locations: &[Option<InstanceLocation>],
) -> Vec<(AccountId32, u32, u64)> {
	instances
		.iter()
		.zip(locations)
		.filter_map(|(instance, location)| location.as_ref()?.contract_nfts_key(*instance))
		.collect()
}

/// The values read from `NftsByOwner` and `ContractNfts` at the locations
/// `Instances` named. Each iterator yields its values in the order its
/// locations appear in the `Instances` read.
struct HeldAtLocations {
	purses: vec::IntoIter<Option<ScarcityNft>>,
	contracts: vec::IntoIter<Option<ScarcityNft>>,
}

impl HeldAtLocations {
	/// Returns the next value read from the map that `location` names.
	fn take_next(&mut self, location: &InstanceLocation) -> Option<ScarcityNft> {
		let held = match location {
			InstanceLocation::Purse(_) => self.purses.next(),
			InstanceLocation::Contract { .. } => self.contracts.next(),
		};
		held.flatten()
	}
}

/// Returns each of `instances` from the value `held` read at the location
/// `locations` names for it, or `None` for an instance with no location.
/// Fails when the map a location names does not hold the instance there,
/// which a read at one block never sees unless the pallet's maps disagree.
fn match_held_instances(
	instances: &[u64],
	locations: &[Option<InstanceLocation>],
	mut held: HeldAtLocations,
) -> Result<Vec<Option<ScarcityNft>>, StorageWatchError> {
	let mut held_instance = |instance: u64, location: &InstanceLocation| {
		let nft = held.take_next(location).filter(|nft| nft.instance == instance);
		nft.ok_or_else(|| location_without_instance(instance, location))
	};
	instances
		.iter()
		.zip(locations)
		.map(|(instance, location)| {
			location.as_ref().map(|location| held_instance(*instance, location)).transpose()
		})
		.collect()
}

/// The error for a `location` that `Scarcity::Instances` names for
/// `instance` but whose map does not hold it there.
fn location_without_instance(instance: u64, location: &InstanceLocation) -> StorageWatchError {
	let reason = format!(
		"Scarcity::Instances places instance {instance} at {location:?}, expected the map it names to hold that instance there"
	);
	StorageWatchError::Chain(RuntimeFailure::host_failure("scarcity_instances_at", reason))
}

/// The error for a block whose `Timestamp::Now` read came back empty, which
/// locks cannot be compared against.
fn chain_time_missing(at: H256) -> StorageWatchError {
	let reason = format!("Timestamp::Now is absent at {at:?}, expected the block's chain time");
	StorageWatchError::Chain(RuntimeFailure::host_failure("scarcity_locks_at", reason))
}

#[cfg(test)]
mod tests;
