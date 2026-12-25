//! [`CoinageStorage`]: [`CoinageChain`] over the People chain.

mod emptying;

use std::sync::Arc;

use subxt::{
	ext::scale_value::Value,
	storage::Address,
	utils::{AccountId32, H256},
};

use super::{
	AliasState, ChainCoin, CoinageChain, Emptying, FREE_TOKEN_INFO, FreeTokenLimits, PALLET,
	recycler_collection,
	storage_entries::{
		account_entry, alias_state_entry, asset_account_entry, coin_entry, coin_lock_entry,
		consumed_token_entry, instance_entry, loaded_member_entry, unloaded_count_entry,
	},
};
use crate::{
	chain::{BlockBackend, ChainHeads, HashAndNumber, Heads, StorageWatchError, WatchedStorage},
	chain_runtime::RuntimeFailure,
	runtime::membership::{
		MemberInclusion, MembersReadError, MembersStorage, RingSnapshot, RingVrfPublicKey,
	},
};

/// [`CoinageChain`] over the storage, heads and blocks of the People chain.
pub struct CoinageStorage {
	storage: Arc<dyn WatchedStorage>,
	rings: MembersStorage,
	heads: Arc<dyn ChainHeads>,
	blocks: Arc<dyn BlockBackend>,
	genesis: H256,
	instance: u32,
}

impl CoinageStorage {
	/// Reads of the pallet's `instance` on the chain with `genesis`.
	pub fn new(
		storage: Arc<dyn WatchedStorage>,
		heads: Arc<dyn ChainHeads>,
		blocks: Arc<dyn BlockBackend>,
		genesis: H256,
		instance: u32,
	) -> Self {
		let rings = MembersStorage::new(storage.clone());
		Self { storage, rings, heads, blocks, genesis, instance }
	}

	/// The value of `entry` at `at` for each of `keys`.
	async fn read_values<Entry>(
		&self,
		at: H256,
		entry: Entry,
		keys: &[Entry::KeyParts],
	) -> Result<Vec<Option<Entry::Value>>, StorageWatchError>
	where
		Entry: Address,
		Entry::KeyParts: Clone,
	{
		self.storage.read_entries_at(self.genesis, at, &entry, keys).await
	}

	/// The value of `entry` at `at` for `key`.
	async fn read_value<Entry>(
		&self,
		at: H256,
		entry: Entry,
		key: Entry::KeyParts,
	) -> Result<Option<Entry::Value>, StorageWatchError>
	where
		Entry: Address,
		Entry::KeyParts: Clone,
	{
		let values = self.read_values(at, entry, &[key]).await?;
		Ok(values.into_iter().flatten().next())
	}

	/// The identifier of the instance's external asset, as the chain gives it;
	/// none when the chain has no such instance.
	async fn external_asset(&self, at: H256) -> Result<Option<Value>, StorageWatchError> {
		let instance = self.read_value(at, instance_entry(), (self.instance,)).await?;
		Ok(instance.map(|record| record.asset_id))
	}
}

#[async_trait::async_trait]
impl CoinageChain for CoinageStorage {
	async fn heads(&self) -> Result<Heads, StorageWatchError> {
		Ok(self.heads.heads(self.genesis).await?)
	}

	async fn coins_at(
		&self,
		at: H256,
		accounts: &[[u8; 32]],
	) -> Result<Vec<Option<ChainCoin>>, StorageWatchError> {
		let owners: Vec<(AccountId32,)> =
			accounts.iter().map(|account| (AccountId32(*account),)).collect();
		let coins = self.read_values(at, coin_entry(), &owners).await?;
		let locks = self.read_values(at, coin_lock_entry(), &owners).await?;
		let coins_and_locks = coins.into_iter().zip(locks);
		Ok(coins_and_locks.map(|(coin, lock)| Some(coin?.with_lock(lock))).collect())
	}

	async fn members_at(
		&self,
		at: H256,
		members: &[[u8; 32]],
	) -> Result<Vec<Option<(u32, i8)>>, StorageWatchError> {
		let keys: Vec<([u8; 32],)> = members.iter().map(|member| (*member,)).collect();
		self.read_values(at, loaded_member_entry(), &keys).await
	}

	async fn member_inclusions_at(
		&self,
		at: H256,
		exponent: i8,
		members: &[[u8; 32]],
	) -> Result<Vec<Option<MemberInclusion>>, StorageWatchError> {
		let collection = recycler_collection(self.instance, exponent);
		let keys: Vec<RingVrfPublicKey> = members.iter().copied().map(RingVrfPublicKey).collect();
		self.rings.member_inclusions(self.genesis, at, collection, &keys).await
	}

	async fn aliases_at(
		&self,
		at: H256,
		exponent: i8,
		ring: u32,
		aliases: &[[u8; 32]],
	) -> Result<Vec<Option<AliasState>>, StorageWatchError> {
		let keys: Vec<(u32, i8, u32, [u8; 32])> =
			aliases.iter().map(|alias| (self.instance, exponent, ring, *alias)).collect();
		let states = self.read_values(at, alias_state_entry(), &keys).await?;
		Ok(states.into_iter().map(|state| state.map(AliasState::from)).collect())
	}

	async fn unloaded_at(
		&self,
		at: H256,
		exponent: i8,
		ring: u32,
	) -> Result<Option<u32>, StorageWatchError> {
		let key = ((self.instance, exponent, ring),);
		match self.read_value(at, unloaded_count_entry(), key).await {
			Ok(count) => Ok(Some(count.unwrap_or(0))),
			Err(StorageWatchError::Incompatible { .. }) => Ok(None),
			Err(error) => Err(error),
		}
	}

	async fn ring_at(
		&self,
		at: H256,
		exponent: i8,
		ring: u32,
	) -> Result<RingSnapshot, MembersReadError> {
		let collection = recycler_collection(self.instance, exponent);
		self.rings.read_ring_snapshot(self.genesis, at, collection, ring).await
	}

	async fn tokens_consumed_at(
		&self,
		at: H256,
		tokens: &[(u32, [u8; 32])],
	) -> Result<Vec<bool>, StorageWatchError> {
		let consumed = self.read_values(at, consumed_token_entry(), tokens).await?;
		Ok(consumed.into_iter().map(|entry| entry.is_some()).collect())
	}

	async fn nonce_at(&self, at: H256, account: [u8; 32]) -> Result<u32, StorageWatchError> {
		let key = (AccountId32(account),);
		let stored = self.read_value(at, account_entry(), key).await?;
		Ok(stored.map_or(0, |account| account.nonce))
	}

	async fn funds_at(&self, at: H256, account: [u8; 32]) -> Result<u128, StorageWatchError> {
		let Some(asset) = self.external_asset(at).await? else { return Ok(0) };
		let key = (asset, AccountId32(account));
		let held = self.read_value(at, asset_account_entry(), key).await?;
		Ok(held.map_or(0, |held| held.balance))
	}

	async fn free_token_limits_at(
		&self,
		at: HashAndNumber,
	) -> Result<FreeTokenLimits, StorageWatchError> {
		let client = self.storage.client_at(self.genesis, at).await?;
		let call = subxt::view_functions::dynamic::<(), (u32, u32)>(PALLET, FREE_TOKEN_INFO, ());
		let limits = client.view_functions().call(call).await;
		let (people, lite_people) = limits.map_err(|error| {
			RuntimeFailure::host_failure("coinage_free_token_limits", error.to_string())
		})?;
		Ok(FreeTokenLimits { people, lite_people })
	}

	async fn emptied_by(
		&self,
		account: [u8; 32],
		since: u64,
		at: HashAndNumber,
	) -> Result<Option<Emptying>, StorageWatchError> {
		self.find_emptying(account, since, at).await
	}
}
