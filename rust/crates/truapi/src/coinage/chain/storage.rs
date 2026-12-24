//! [`CoinageStorage`]: [`CoinageChain`] over the People chain.

mod emptying;

use std::sync::Arc;

use subxt::{
	dynamic::At,
	ext::{
		frame_decode::storage::{IntoDecodableValues, IntoEncodableValues},
		scale_value::Value,
	},
	storage::dynamic,
	utils::{AccountId32, H256},
};

use super::{
	AliasState, ChainCoin, CoinageChain, Emptying, FREE_TOKEN_INFO, FreeTokenLimits, PALLET,
	recycler_collection,
	stored_values::{ALIAS_STATES, StoredCoin, count_or_zero, decode_alias_state, number_in_field},
};
use crate::{
	chain::{BlockBackend, ChainHeads, HashAndNumber, Heads, StorageWatchError, WatchedStorage},
	chain_runtime::RuntimeFailure,
	runtime::membership::{
		MemberInclusion, MembersReadError, MembersStorage, RingSnapshot, RingVrfPublicKey,
	},
};

/// The pallet's storage of how many aliases each ring has unloaded.
const UNLOADED_COUNTS: &str = "RecyclersUnloadedCount";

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

	/// The values of `pallet::entry` at `at` for each of `keys`, decoded as
	/// dynamic values.
	async fn read_values<K>(
		&self,
		at: H256,
		pallet: &'static str,
		entry: &'static str,
		keys: &[K],
	) -> Result<Vec<Option<Value>>, StorageWatchError>
	where
		K: IntoEncodableValues + IntoDecodableValues + Clone,
	{
		let address = dynamic::<K, Value>(pallet, entry);
		self.storage.read_entries_at(self.genesis, at, &address, keys).await
	}

	/// The value of `pallet::entry` at `at` for `key`, decoded as a dynamic
	/// value.
	async fn read_value<K>(
		&self,
		at: H256,
		pallet: &'static str,
		entry: &'static str,
		key: K,
	) -> Result<Option<Value>, StorageWatchError>
	where
		K: IntoEncodableValues + IntoDecodableValues + Clone,
	{
		let values = self.read_values(at, pallet, entry, &[key]).await?;
		Ok(values.into_iter().flatten().next())
	}

	/// The identifier of the instance's external asset, as the chain gives it;
	/// none when the chain has no such instance.
	async fn external_asset(&self, at: H256) -> Result<Option<Value>, StorageWatchError> {
		let instance = self.read_value(at, PALLET, "Instances", (self.instance,)).await?;
		Ok(instance.and_then(|record| record.at("asset_id").cloned()))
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
		let address = dynamic::<(AccountId32,), StoredCoin>(PALLET, "CoinsByOwner");
		let coins = self.storage.read_entries_at(self.genesis, at, &address, &owners).await?;
		let locks = self.read_values(at, PALLET, "LockedCoins", &owners).await?;
		let coins_and_locks = coins.into_iter().zip(locks);
		Ok(coins_and_locks
			.map(|(coin, lock)| Some(coin?.with_lock(lock.as_ref())))
			.collect())
	}

	async fn members_at(
		&self,
		at: H256,
		members: &[[u8; 32]],
	) -> Result<Vec<Option<(u32, i8)>>, StorageWatchError> {
		let keys: Vec<([u8; 32],)> = members.iter().map(|member| (*member,)).collect();
		let address = dynamic::<([u8; 32],), (u32, i8)>(PALLET, "RecyclersCoinToRecycler");
		self.storage.read_entries_at(self.genesis, at, &address, &keys).await
	}

	async fn places_at(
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
		let states = self.read_values(at, PALLET, ALIAS_STATES, &keys).await?;
		states
			.iter()
			.map(|state| state.as_ref().map(decode_alias_state).transpose())
			.collect()
	}

	async fn unloaded_at(
		&self,
		at: H256,
		exponent: i8,
		ring: u32,
	) -> Result<Option<u32>, StorageWatchError> {
		let key = ((self.instance, exponent, ring),);
		match self.read_value(at, PALLET, UNLOADED_COUNTS, key).await {
			Ok(count) => Ok(Some(count_or_zero(count.as_ref()))),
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
		let consumed = self.read_values(at, PALLET, "ConsumedFreeUnloadTokens", tokens).await?;
		Ok(consumed.into_iter().map(|entry| entry.is_some()).collect())
	}

	async fn nonce_at(&self, at: H256, account: [u8; 32]) -> Result<u32, StorageWatchError> {
		let info = self.read_value(at, "System", "Account", (AccountId32(account),)).await?;
		let nonce = info.and_then(|info| number_in_field(&info, "nonce"));
		Ok(nonce.unwrap_or(0) as u32)
	}

	async fn funds_at(&self, at: H256, account: [u8; 32]) -> Result<u128, StorageWatchError> {
		let Some(asset) = self.external_asset(at).await? else { return Ok(0) };
		let held = self.read_value(at, "Assets", "Account", (asset, AccountId32(account))).await?;
		let balance = held.and_then(|held| number_in_field(&held, "balance"));
		Ok(balance.unwrap_or(0))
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
