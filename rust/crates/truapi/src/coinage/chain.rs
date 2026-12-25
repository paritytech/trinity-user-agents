//! The coinage pallet as the layer uses it (design section 1, the chain): the
//! names the layer looks up in the runtime description, which A3's
//! `validate` checks, and [`CoinageChain`], which reads the pallet's storage
//! and the members pallet's recycler rings at a block.

mod storage;
mod stored_values;

pub use storage::CoinageStorage;

use subxt::utils::H256;

use crate::{
	chain::{HashAndNumber, Heads, StorageWatchError},
	runtime::membership::{MemberInclusion, MembersReadError, RingCollectionId, RingSnapshot},
};

/// The pallet's name in the runtime.
pub const PALLET: &str = "Coinage";

/// The transaction extension whose value is a coinage origin.
pub const EXTENSION: &str = "AsCoinage";

/// The extension that carries the sr25519 signature of a coin origin and of
/// an unpaid signed load.
pub const VERIFY_SIGNATURE: &str = "VerifyMultiSignature";

/// Splits a coin into coins of smaller exponents.
pub const SPLIT: &str = "split";
/// Moves a coin to a fresh account.
pub const TRANSFER: &str = "transfer";
/// Recycles a coin into a recycler entry.
pub const LOAD_WITH_COIN: &str = "load_recycler_with_coin";
/// Loads recycler entries from the external asset, paid by nobody.
pub const LOAD_UNPAID_BATCH: &str = "load_recycler_with_external_asset_unpaid_batch";
/// Unloads recycler entries into coins.
pub const UNLOAD_INTO_COINS: &str = "unload_recycler_into_coins";
/// Unloads recycler entries into the external asset.
pub const UNLOAD_INTO_EXTERNAL: &str = "unload_recycler_into_external_asset";
/// Unloads recycler entries into the external asset and reloads the surplus
/// into fresh entries in the same transaction (F3 invariant 3).
pub const UNLOAD_INTO_EXTERNAL_AND_LOADED: &str =
	"unload_recycler_into_external_asset_and_loaded_coins";

/// The view function that gives the free unload tokens a person of each
/// collection may spend in one period (D1).
pub const FREE_TOKEN_INFO: &str = "get_free_unload_token_info";

/// Every call the layer submits on the coinage pallet.
pub const CALLS: [&str; 7] = [
	SPLIT,
	TRANSFER,
	LOAD_WITH_COIN,
	LOAD_UNPAID_BATCH,
	UNLOAD_INTO_COINS,
	UNLOAD_INTO_EXTERNAL,
	UNLOAD_INTO_EXTERNAL_AND_LOADED,
];

/// The origin of a transaction signed by a coin's own key.
pub const AS_COIN: &str = "AsCoin";
/// The origin of an unload paid by a free token of a person.
pub const AS_TOKEN_PEOPLE: &str = "AsUnloadTokenPeople";
/// The origin of an unload paid by a free token of a lite person.
pub const AS_TOKEN_LITE_PEOPLE: &str = "AsUnloadTokenLitePeople";
/// The origin of a load from the external asset that nobody pays for.
pub const AS_UNPAID_SIGNED: &str = "InfallibleUnpaidSigned";

/// Every origin the layer uses, as variants of the extension's value.
pub const ORIGINS: [&str; 4] = [AS_COIN, AS_TOKEN_PEOPLE, AS_TOKEN_LITE_PEOPLE, AS_UNPAID_SIGNED];

/// The smallest legal exponent, an `i8`.
pub const MINIMUM_EXPONENT: &str = "MinimumExponent";
/// The largest legal exponent, an `i8`.
pub const MAXIMUM_EXPONENT: &str = "MaximumExponent";
/// The most coins one split, or one unload's reload, may create.
pub const MAX_SPLIT_OUTPUTS: &str = "MaxSplitOutputs";
/// The most entries one unload may present.
pub const MAX_CONSOLIDATION: &str = "MaxConsolidation";
/// The most entries one unpaid load may create.
pub const MAX_BATCH_UNPAID_LOAD: &str = "MaxBatchUnpaidLoad";
/// The size of a recycler ring, as a `RingExponent`.
pub const RECYCLER_RING_EXPONENT: &str = "RecyclerRingExponent";
/// The length of one free-token period, in seconds.
pub const TOKEN_PERIOD: &str = "UnloadTokenTimePeriodPeopleLitePeople";
/// The base of a coin's lock after a failed dispatch, in seconds.
pub const COIN_FAILURE_LOCK_PERIOD: &str = "CoinFailureLockPeriod";

/// The identifier of the recycler ring collection for `exponent` of
/// `instance`: `coinage/recycler`, the instance little-endian, the exponent
/// as a byte, padded with zeros.
pub fn recycler_collection(instance: u32, exponent: i8) -> RingCollectionId {
	let mut identifier = [0u8; 32];
	identifier[..16].copy_from_slice(b"coinage/recycler");
	identifier[16..20].copy_from_slice(&instance.to_le_bytes());
	identifier[20] = exponent.to_le_bytes()[0];
	RingCollectionId(identifier)
}

/// A coin as the pallet stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainCoin {
	/// Its instance.
	pub instance: u32,
	/// Its exponent, signed as the pallet stores it.
	pub value: i8,
	/// Its age.
	pub age: u16,
	/// When its lock after a failed dispatch ends, in Unix seconds.
	pub locked_until: Option<u64>,
}

/// An alias's state in a recycler ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AliasState {
	/// Locked by a failed dispatch until this time, in Unix seconds.
	Locked(u64),
	/// Consumed by a successful unload.
	Unloaded,
}

/// The free unload tokens a person of each collection may spend in one
/// period, as [`FREE_TOKEN_INFO`] returns them: the allowance at the
/// current unload fee, capped by the pallet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreeTokenLimits {
	/// For a member of the People collection.
	pub people: u32,
	/// For a member of the LitePeople collection.
	pub lite_people: u32,
}

/// The coinage pallet's storage, and the members pallet's recycler rings,
/// read at one block. Every read of several keys is one batch, in which a
/// missing value reads as none.
#[async_trait::async_trait]
pub trait CoinageChain: Send + Sync {
	/// The chain's finalized and best heads.
	async fn heads(&self) -> Result<Heads, StorageWatchError>;
	/// The coin at each account, with its lock.
	async fn coins_at(
		&self,
		at: H256,
		accounts: &[[u8; 32]],
	) -> Result<Vec<Option<ChainCoin>>, StorageWatchError>;
	/// The instance and exponent each member key was loaded under.
	async fn members_at(
		&self,
		at: H256,
		members: &[[u8; 32]],
	) -> Result<Vec<Option<(u32, i8)>>, StorageWatchError>;
	/// Whether and where each member key is in a ring of the recycler
	/// collection of `exponent`; none for a key that is not a member.
	async fn places_at(
		&self,
		at: H256,
		exponent: i8,
		members: &[[u8; 32]],
	) -> Result<Vec<Option<MemberInclusion>>, StorageWatchError>;
	/// The state of each alias in ring `ring` of `exponent`, none for an
	/// alias the pallet holds nothing for. A held value that is not an
	/// `AliasState` fails the read, so it is never taken for a free alias.
	async fn aliases_at(
		&self,
		at: H256,
		exponent: i8,
		ring: u32,
		aliases: &[[u8; 32]],
	) -> Result<Vec<Option<AliasState>>, StorageWatchError>;
	/// Ring `ring` of `exponent` as its root commits to it. It has the members
	/// and the revision that a proof needs, both from one block.
	///
	/// Fails with [`MembersReadError::RingNotFound`] for a ring without a
	/// root, and with [`MembersReadError::IncompleteRing`] when the chain lists
	/// fewer keys than the root commits to.
	async fn ring_at(
		&self,
		at: H256,
		exponent: i8,
		ring: u32,
	) -> Result<RingSnapshot, MembersReadError>;
	/// How many aliases an unload has marked in ring `ring` of `exponent`;
	/// none when the runtime keeps no such count.
	async fn unloaded_at(
		&self,
		at: H256,
		exponent: i8,
		ring: u32,
	) -> Result<Option<u32>, StorageWatchError>;
	/// Whether each free token identity, a period and the person's alias in
	/// it, is recorded as consumed.
	async fn tokens_consumed_at(
		&self,
		at: H256,
		tokens: &[(u32, [u8; 32])],
	) -> Result<Vec<bool>, StorageWatchError>;
	/// The free unload tokens of one period, by collection.
	async fn free_token_limits_at(
		&self,
		at: HashAndNumber,
	) -> Result<FreeTokenLimits, StorageWatchError>;
	/// An account's next nonce.
	async fn nonce_at(&self, at: H256, account: [u8; 32]) -> Result<u32, StorageWatchError>;
	/// What an account holds of the instance's external asset, in the
	/// asset's units; zero for an account that holds none.
	async fn funds_at(&self, at: H256, account: [u8; 32]) -> Result<u128, StorageWatchError>;
	/// The hash of the transaction that emptied a coin's account, and the
	/// number of the block that included it, given the account held the
	/// coin at block `since` and is empty at `at`; none when no transaction
	/// that coin signed is found there.
	async fn emptied_by(
		&self,
		account: [u8; 32],
		since: u64,
		at: HashAndNumber,
	) -> Result<Option<Emptying>, StorageWatchError>;
}

/// The transaction that emptied a coin's account.
#[derive(Clone, Copy)]
pub struct Emptying {
	/// Its hash.
	pub transaction: [u8; 32],
	/// The number of the block that included it.
	pub block: u64,
}

#[cfg(test)]
mod tests;
