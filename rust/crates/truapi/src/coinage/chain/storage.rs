//! [`CoinageStorage`]: [`CoinageChain`] over the People chain.

use std::sync::Arc;

use futures::future::try_join;
use subxt::{
	ext::scale_value::Value,
	storage::Address,
	utils::{AccountId32, H256},
};

use super::{
	AliasState, ChainCoin, CoinageChain, FreeTokenLimits, LoadedEntry, RecyclerRing,
	free_token_limits::read_free_token_limits,
	storage_entries::{
		account_entry, alias_state_entry, asset_account_entry, coin_entry, coin_lock_entry,
		consumed_token_entry, instance_entry, loaded_member_entry, unloaded_count_entry,
	},
};
use crate::{
	chain::{
		ChainHeads, HashAndNumber, Heads, StorageWatchError, WatchedStorage, timestamp_now_entry,
	},
	chain_runtime::RuntimeFailure,
};

/// [`CoinageChain`] over the storage and heads of the People chain.
pub struct CoinageStorage {
	storage: Arc<dyn WatchedStorage>,
	heads: Arc<dyn ChainHeads>,
	genesis: H256,
	instance: u32,
}

impl CoinageStorage {
	/// Reads of the pallet's `instance` on the chain with `genesis`.
	pub fn new(
		storage: Arc<dyn WatchedStorage>,
		heads: Arc<dyn ChainHeads>,
		genesis: H256,
		instance: u32,
	) -> Self {
		Self { storage, heads, genesis, instance }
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

	async fn time_at(&self, at: H256) -> Result<u64, StorageWatchError> {
		let milliseconds = self.read_value(at, timestamp_now_entry(), ()).await?;
		let milliseconds = milliseconds.ok_or_else(|| {
			let reason =
				format!("Timestamp::Now is absent at {at:?}, expected the time of the block");
			RuntimeFailure::host_failure("coinage_block_time", reason)
		})?;
		Ok(milliseconds / 1000)
	}

	async fn coins_at(
		&self,
		at: H256,
		accounts: &[[u8; 32]],
	) -> Result<Vec<Option<ChainCoin>>, StorageWatchError> {
		let owners: Vec<(AccountId32,)> =
			accounts.iter().map(|account| (AccountId32(*account),)).collect();
		let read_coins = self.read_values(at, coin_entry(), &owners);
		let read_locks = self.read_values(at, coin_lock_entry(), &owners);
		let (coins, locks) = try_join(read_coins, read_locks).await?;
		let coins_and_locks = coins.into_iter().zip(locks);
		let coins =
			coins_and_locks.map(|(coin, lock)| Some(ChainCoin::from_chain_data(coin?, lock)));
		Ok(coins.collect())
	}

	async fn members_at(
		&self,
		at: H256,
		members: &[[u8; 32]],
	) -> Result<Vec<Option<LoadedEntry>>, StorageWatchError> {
		let keys: Vec<([u8; 32],)> = members.iter().map(|member| (*member,)).collect();
		let loaded = self.read_values(at, loaded_member_entry(), &keys).await?;
		let entry = |(instance, exponent)| LoadedEntry { instance, exponent };
		Ok(loaded.into_iter().map(|loaded| loaded.map(entry)).collect())
	}

	async fn aliases_at(
		&self,
		at: H256,
		aliases: &[(RecyclerRing, [u8; 32])],
	) -> Result<Vec<Option<AliasState>>, StorageWatchError> {
		let keys: Vec<(u32, i8, u32, [u8; 32])> = aliases
			.iter()
			.map(|(ring, alias)| (self.instance, ring.exponent.to_chain(), ring.index, *alias))
			.collect();
		let states = self.read_values(at, alias_state_entry(), &keys).await?;
		Ok(states.into_iter().map(|state| state.map(AliasState::from)).collect())
	}

	async fn unloaded_at(
		&self,
		at: H256,
		rings: &[RecyclerRing],
	) -> Result<Vec<Option<u32>>, StorageWatchError> {
		let key = |ring: &RecyclerRing| ((self.instance, ring.exponent.to_chain(), ring.index),);
		let keys: Vec<((u32, i8, u32),)> = rings.iter().map(key).collect();
		match self.read_values(at, unloaded_count_entry(), &keys).await {
			Ok(counts) => Ok(counts.into_iter().map(|count| Some(count.unwrap_or(0))).collect()),
			Err(StorageWatchError::Incompatible { .. }) => Ok(vec![None; rings.len()]),
			Err(error) => Err(error),
		}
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
		let limits = read_free_token_limits(&client).await;
		Ok(limits.map_err(|reason| {
			RuntimeFailure::host_failure("coinage_free_token_limits", reason.to_string())
		})?)
	}
}

#[cfg(test)]
mod tests;
