//! [`AssetReader`]: what one block of the People chain shows for coins and entries.
//!
//! The reader returns what the chain stores. `CoinRead::from_chain_data` and
//! `EntryRead::from_chain_data` say what that is to the layer.
//!
//! The number of requests does not depend on how many denominations and rings the assets are
//! in. Each kind of value is one read of many keys, which is divided only when there are
//! hundreds of them. Reads that do not need each other's answers run at the same time.

mod from_chain_data;

use std::collections::HashMap;

use futures::future::try_join;
use itertools::Itertools;
use subxt::utils::H256;

use super::{
	Asset, Exponent,
	assembly::AssetKeys,
	chain::{AliasState, ChainCoin, CoinageChainReader, LoadedEntry, RecyclerRing},
	ledger::AssetRecord,
};
use crate::{
	chain::StorageWatchError,
	runtime::membership::{MemberInclusion, RingVrfPublicKey},
};

/// Reads coins and entries at one block.
pub struct AssetReader<'a> {
	chain: &'a CoinageChainReader,
	at: H256,
	keys: &'a AssetKeys,
}

/// What the chain stores about the key of an entry.
///
/// Two pallets know it. The members pallet knows whether and where the key is in a ring. The
/// coinage pallet knows by the alias whether the entry was unloaded or is locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainEntry {
	/// Whether and where the key is in a ring. None when the chain does not list it.
	pub inclusion: Option<MemberInclusion>,
	/// The state of the entry's alias in its ring. None for a free alias, and for a key
	/// that is in no ring.
	pub alias: Option<AliasState>,
	/// How many aliases of the ring are unloaded. None for a key that is in no ring, and on
	/// a runtime that keeps no such count.
	pub unloaded_in_ring: Option<u32>,
}

/// An entry that is read, with the keys the chain knows it by.
struct EntryKeys {
	asset: Asset,
	exponent: Exponent,
	member: [u8; 32],
	alias: [u8; 32],
}

/// An entry that is read, and whether and where the chain lists its key in a ring.
struct LocatedEntry {
	keys: EntryKeys,
	inclusion: Option<MemberInclusion>,
}

impl<'a> AssetReader<'a> {
	/// A reader of `chain` at the block `at`. `keys` name the layer's own assets.
	pub fn new(chain: &'a CoinageChainReader, at: H256, keys: &'a AssetKeys) -> Self {
		Self { chain, at, keys }
	}

	/// The coin at the account of each of `coins`, or none where the account holds none.
	/// A coin that could not be read has no item in the map.
	pub async fn read_coins(&self, coins: &[Asset]) -> HashMap<Asset, Option<ChainCoin>> {
		let account = |coin: &Asset| Some((*coin, self.coin_account(coin)?));
		let (coins, accounts): (Vec<Asset>, Vec<[u8; 32]>) =
			coins.iter().filter_map(account).unzip();
		match self.chain.coinage.coins_at(self.at, &accounts).await {
			Ok(found) => coins.into_iter().zip(found).collect(),
			Err(error) => {
				tracing::debug!(%error, "coins could not be read");
				HashMap::new()
			},
		}
	}

	/// What the chain stores about each of `entries`. An entry that could not be read has no
	/// item in the map.
	pub async fn read_entries(&self, entries: &[AssetRecord]) -> HashMap<Asset, ChainEntry> {
		let entries = entries.iter().filter_map(|entry| self.entry_keys(entry)).collect();
		self.read_entries_with_keys(entries).await.unwrap_or_else(|error| {
			tracing::debug!(%error, "entries could not be read");
			HashMap::new()
		})
	}

	/// What was loaded with the key of each of `entries`, or none for a key that the chain does
	/// not list as loaded. An entry that could not be read has no item in the map.
	pub async fn read_loaded_entries(
		&self,
		entries: &[AssetRecord],
	) -> HashMap<Asset, Option<LoadedEntry>> {
		let member =
			|entry: &AssetRecord| Some((entry.asset, self.keys.member(&entry.asset).ok()?));
		let (entries, members): (Vec<Asset>, Vec<[u8; 32]>) =
			entries.iter().filter_map(member).unzip();
		match self.chain.coinage.members_at(self.at, &members).await {
			Ok(loaded) => entries.into_iter().zip(loaded).collect(),
			Err(error) => {
				tracing::debug!(%error, "the loaded entries could not be read");
				HashMap::new()
			},
		}
	}

	/// The account of `coin`, or none when its key cannot be derived. A peer's coin is
	/// named by its account.
	fn coin_account(&self, coin: &Asset) -> Option<[u8; 32]> {
		match coin {
			Asset::PeerCoin(account) => Some(*account),
			Asset::Coin { .. } | Asset::Entry { .. } => self.keys.coin_account(coin).ok(),
		}
	}

	fn entry_keys(&self, entry: &AssetRecord) -> Option<EntryKeys> {
		let member = self.keys.member(&entry.asset).ok()?;
		let alias = self.keys.alias(&entry.asset).ok()?;
		Some(EntryKeys { asset: entry.asset, exponent: entry.exponent, member, alias })
	}

	/// Reads first in which rings the entries are, because the aliases and the counts are
	/// stored by ring.
	async fn read_entries_with_keys(
		&self,
		entries: Vec<EntryKeys>,
	) -> Result<HashMap<Asset, ChainEntry>, StorageWatchError> {
		let entries = self.locate_entries(entries).await?;
		let (aliases, unloaded_counts) =
			try_join(self.read_aliases(&entries), self.read_unloaded_counts(&entries)).await?;
		let read = |entry: &LocatedEntry| {
			let LocatedEntry { keys, inclusion } = entry;
			let alias = aliases.get(&keys.alias).copied();
			let unloaded_in_ring =
				entry.ring().and_then(|ring| unloaded_counts.get(&ring).copied());
			(keys.asset, ChainEntry { inclusion: *inclusion, alias, unloaded_in_ring })
		};
		Ok(entries.iter().map(read).collect())
	}

	async fn locate_entries(
		&self,
		entries: Vec<EntryKeys>,
	) -> Result<Vec<LocatedEntry>, StorageWatchError> {
		let member = |entry: &EntryKeys| (entry.exponent, RingVrfPublicKey(entry.member));
		let members: Vec<(Exponent, RingVrfPublicKey)> = entries.iter().map(member).collect();
		let inclusions = self.chain.recycler_inclusions(self.at, &members).await?;
		let located = entries.into_iter().zip(inclusions);
		Ok(located.map(|(keys, inclusion)| LocatedEntry { keys, inclusion }).collect())
	}

	/// The state of the alias of each of `entries` that is in a ring, by alias. A free
	/// alias has no item in the map.
	async fn read_aliases(
		&self,
		entries: &[LocatedEntry],
	) -> Result<HashMap<[u8; 32], AliasState>, StorageWatchError> {
		let aliases: Vec<(RecyclerRing, [u8; 32])> = entries
			.iter()
			.filter_map(|entry| Some((entry.ring()?, entry.keys.alias)))
			.collect();
		let states = self.chain.coinage.aliases_at(self.at, &aliases).await?;
		let states = aliases.into_iter().zip(states);
		Ok(states.filter_map(|((_, alias), state)| Some((alias, state?))).collect())
	}

	/// How many aliases of each ring of `entries` are unloaded. Empty when the runtime keeps no
	/// such count.
	async fn read_unloaded_counts(
		&self,
		entries: &[LocatedEntry],
	) -> Result<HashMap<RecyclerRing, u32>, StorageWatchError> {
		let rings: Vec<RecyclerRing> =
			entries.iter().filter_map(LocatedEntry::ring).unique().collect();
		let counts = self.chain.coinage.unloaded_at(self.at, &rings).await?;
		Ok(rings.into_iter().zip(counts.unwrap_or_default()).collect())
	}
}

impl LocatedEntry {
	/// The ring that lists the key. None for a key in no ring.
	fn ring(&self) -> Option<RecyclerRing> {
		match self.inclusion? {
			MemberInclusion::Included { ring, .. } => {
				Some(RecyclerRing { exponent: self.keys.exponent, index: ring.ring_index })
			},
			MemberInclusion::Onboarding | MemberInclusion::Suspended => None,
		}
	}
}
