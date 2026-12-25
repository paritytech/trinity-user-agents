//! [`AssetReader`]: what one block shows of coins and entries. F1 reads every
//! asset with it, C2 the inputs of a transaction it is about to decide, and F4
//! the entries a scan found.
//!
//! The number of reads does not depend on the number of assets, denominations or
//! rings. Each kind of value is one read of many keys, and the reads that do not need
//! each other's answers run side by side.

use std::collections::{BTreeSet, HashMap};

use futures::future::{join, try_join};
use subxt::utils::H256;

use super::{
	Asset, ChainParams, Snapshot,
	assembly::{AssetKeys, chain_exponent},
	asset_reads::RingReads,
	chain::{AliasState, CoinageChain, RecyclerRing, recycler_collection},
	ledger::{AssetRecord, CoinRead, EntryRead, ReadOutcome},
};
use crate::{
	chain::StorageWatchError,
	runtime::membership::{CollectionMember, MemberInclusion, MembersReader, RingVrfPublicKey},
};

/// Whether to read how many aliases of each ring are unloaded. Only the
/// readiness of an entry needs that count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnloadedCounts {
	/// Read them.
	Read,
	/// Leave them unknown.
	Skip,
}

/// Reads coins and entries at one block.
pub struct AssetReader<'a> {
	/// Reads the coinage pallet of the People chain.
	pub chain: &'a dyn CoinageChain,
	/// Reads the members pallet of the People chain, which holds the recycler
	/// rings.
	pub members: &'a dyn MembersReader,
	/// The People chain's genesis.
	pub people_genesis: H256,
	/// The block.
	pub at: H256,
	/// The keys of the layer's own assets.
	pub keys: &'a AssetKeys,
	/// The parameters of the chain.
	pub params: &'a ChainParams,
	/// Whether to read the unloaded counts of the entries' rings.
	pub unloaded_counts: UnloadedCounts,
}

/// An entry that is read, with the keys the chain knows it by.
struct EntryKeys {
	asset: Asset,
	/// Its exponent as the chain stores it.
	exponent: i8,
	member: [u8; 32],
	alias: [u8; 32],
}

/// An entry with the place of its key.
type PlacedEntry = (EntryKeys, Option<MemberInclusion>);

impl AssetReader<'_> {
	/// What the block shows for each of `assets`, whose entries `view` knows the
	/// denominations of. An asset whose read failed is missing.
	pub async fn read(&self, assets: &[Asset], view: &Snapshot) -> HashMap<Asset, ReadOutcome> {
		let (entries, coins): (Vec<Asset>, Vec<Asset>) =
			assets.iter().copied().partition(Asset::is_entry);
		let entries: Vec<AssetRecord> =
			entries.iter().filter_map(|entry| view.asset(entry)).copied().collect();
		let (coins, entries) = join(self.read_coins(&coins), self.read_entries(&entries)).await;
		let log = |error: &StorageWatchError| {
			tracing::debug!(%error, "coinage assets could not be read");
		};
		let coins = coins.inspect_err(log).unwrap_or_default();
		let entries = entries.inspect_err(log).unwrap_or_default();
		coins.into_iter().chain(entries).collect()
	}

	/// What the block shows at the account of each of `coins`. A coin without a key is
	/// missing.
	async fn read_coins(
		&self,
		coins: &[Asset],
	) -> Result<Vec<(Asset, ReadOutcome)>, StorageWatchError> {
		let account = |coin: &Asset| match coin {
			Asset::PeerCoin(account) => Some((*coin, *account)),
			Asset::Coin { .. } | Asset::Entry { .. } => {
				Some((*coin, self.keys.coin_account(coin).ok()?))
			},
		};
		let (coins, accounts): (Vec<Asset>, Vec<[u8; 32]>) =
			coins.iter().filter_map(account).unzip();
		let found = self.chain.coins_at(self.at, &accounts).await?;
		let reads = found
			.into_iter()
			.map(|coin| ReadOutcome::Coin(CoinRead::from_chain_data(coin, self.params)));
		Ok(coins.into_iter().zip(reads).collect())
	}

	/// What the block shows for each of `entries`. An entry without a key is missing.
	pub async fn read_entries(
		&self,
		entries: &[AssetRecord],
	) -> Result<Vec<(Asset, ReadOutcome)>, StorageWatchError> {
		let keys = entries.iter().filter_map(|entry| self.derive_entry_keys(entry)).collect();
		let placed = self.read_places(keys).await?;
		let (aliases, unloaded) =
			try_join(self.read_aliases(&placed), self.read_unloaded_counts(&placed)).await?;
		let read = |(entry, inclusion): &PlacedEntry| {
			let ring = RingReads {
				alias: aliases.get(&entry.alias).copied(),
				unloaded: entry
					.ring(*inclusion)
					.and_then(|ring| unloaded.get(&ring).copied().flatten()),
			};
			let read = EntryRead::from_chain_data(*inclusion, ring, self.params);
			(entry.asset, ReadOutcome::Entry(read))
		};
		Ok(placed.iter().map(read).collect())
	}

	fn derive_entry_keys(&self, entry: &AssetRecord) -> Option<EntryKeys> {
		Some(EntryKeys {
			asset: entry.asset,
			exponent: chain_exponent(entry.exponent),
			member: self.keys.member(&entry.asset).ok()?,
			alias: self.keys.alias(&entry.asset).ok()?,
		})
	}

	/// Whether and where the key of each of `entries` is in a ring.
	async fn read_places(
		&self,
		entries: Vec<EntryKeys>,
	) -> Result<Vec<PlacedEntry>, StorageWatchError> {
		let instance = self.params.config().instance;
		let member = |entry: &EntryKeys| CollectionMember {
			collection: recycler_collection(instance, entry.exponent),
			key: RingVrfPublicKey(entry.member),
		};
		let members: Vec<CollectionMember> = entries.iter().map(member).collect();
		let inclusions =
			self.members.member_inclusions(self.people_genesis, self.at, &members).await?;
		Ok(entries.into_iter().zip(inclusions).collect())
	}

	/// The state of the alias of each of `entries` that is in a ring. A free alias is
	/// missing.
	async fn read_aliases(
		&self,
		entries: &[PlacedEntry],
	) -> Result<HashMap<[u8; 32], AliasState>, StorageWatchError> {
		let aliases: Vec<(RecyclerRing, [u8; 32])> = entries
			.iter()
			.filter_map(|(entry, inclusion)| Some((entry.ring(*inclusion)?, entry.alias)))
			.collect();
		let states = self.chain.aliases_at(self.at, &aliases).await?;
		let held = aliases.into_iter().zip(states);
		Ok(held.filter_map(|((_, alias), state)| Some((alias, state?))).collect())
	}

	/// How many aliases of each ring of `entries` are unloaded; none when the runtime
	/// keeps no count. Empty when the counts are not asked for.
	async fn read_unloaded_counts(
		&self,
		entries: &[PlacedEntry],
	) -> Result<HashMap<RecyclerRing, Option<u32>>, StorageWatchError> {
		if self.unloaded_counts == UnloadedCounts::Skip {
			return Ok(HashMap::new());
		}
		let rings: BTreeSet<RecyclerRing> =
			entries.iter().filter_map(|(entry, inclusion)| entry.ring(*inclusion)).collect();
		let rings: Vec<RecyclerRing> = rings.into_iter().collect();
		let counts = self.chain.unloaded_at(self.at, &rings).await?;
		Ok(rings.into_iter().zip(counts).collect())
	}
}

impl EntryKeys {
	/// The ring that lists the key of the entry, whose place is `inclusion`.
	fn ring(&self, inclusion: Option<MemberInclusion>) -> Option<RecyclerRing> {
		match inclusion? {
			MemberInclusion::Included { ring, .. } => {
				Some(RecyclerRing { exponent: self.exponent, index: ring.ring_index })
			},
			MemberInclusion::Onboarding | MemberInclusion::Suspended => None,
		}
	}
}
