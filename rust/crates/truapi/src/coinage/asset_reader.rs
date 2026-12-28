//! [`AssetReader`]: what one block of the People chain shows for coins and entries.
//!
//! The reader returns what the chain stores. `CoinRead::from_chain_data` and
//! `EntryRead::from_chain_data` say what that is to the layer.

mod from_chain_data;

use std::collections::{BTreeMap, HashMap};

use itertools::Itertools;
use subxt::utils::H256;

use super::{
	Asset, Exponent,
	assembly::AssetKeys,
	chain::{AliasState, ChainCoin, PeopleChain, RecyclerRing},
	ledger::AssetRecord,
};
use crate::{
	chain::StorageWatchError,
	runtime::membership::{MemberInclusion, RingVrfPublicKey},
};

/// Reads coins and entries at one block.
pub struct AssetReader<'a> {
	people: &'a PeopleChain,
	at: H256,
	keys: &'a AssetKeys,
}

/// What the chain stores about the key of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainEntry {
	/// Whether and where the key is in a ring. None when the chain does not list it.
	pub inclusion: Option<MemberInclusion>,
	/// The state of the entry's alias in its ring. None for a free alias, and for a key
	/// that is in no ring.
	pub alias: Option<AliasState>,
	/// How many aliases of the ring are unloaded. None when that is not known.
	pub unloaded_in_ring: Option<u32>,
}

/// An entry that is read, with the keys the chain knows it by.
struct EntryKeys {
	asset: Asset,
	member: [u8; 32],
	alias: [u8; 32],
}

impl<'a> AssetReader<'a> {
	/// A reader of `people` at the block `at`. `keys` name the layer's own assets.
	pub fn new(people: &'a PeopleChain, at: H256, keys: &'a AssetKeys) -> Self {
		Self { people, at, keys }
	}

	/// The coin at the account of each of `coins`, or none where the account holds none.
	/// A coin that could not be read is missing.
	pub async fn read_coins(&self, coins: &[Asset]) -> HashMap<Asset, Option<ChainCoin>> {
		let account = |coin: &Asset| Some((*coin, self.coin_account(coin)?));
		let (coins, accounts): (Vec<Asset>, Vec<[u8; 32]>) =
			coins.iter().filter_map(account).unzip();
		match self.people.coinage.coins_at(self.at, &accounts).await {
			Ok(found) => coins.into_iter().zip(found).collect(),
			Err(error) => {
				tracing::debug!(%error, "coins could not be read");
				HashMap::new()
			},
		}
	}

	/// What the chain stores about each of `entries`. An entry that could not be read is
	/// missing. The unloaded aliases of the rings are not counted.
	pub async fn read_entries(&self, entries: &[AssetRecord]) -> HashMap<Asset, ChainEntry> {
		let entries_by_exponent = entries.iter().into_group_map_by(|entry| entry.exponent);
		let mut read = HashMap::new();
		for (exponent, entries) in entries_by_exponent {
			match self.read_entries_of_exponent(exponent, &entries).await {
				Ok(found) => read.extend(found),
				Err(error) => tracing::debug!(%error, "entries could not be read"),
			}
		}
		read
	}

	/// The exponent that each of `entries` was loaded under, or none for one that the chain
	/// does not list as loaded. An entry that could not be read is missing.
	pub async fn read_loaded_exponents(
		&self,
		entries: &[AssetRecord],
	) -> HashMap<Asset, Option<i8>> {
		let member =
			|entry: &AssetRecord| Some((entry.asset, self.keys.member(&entry.asset).ok()?));
		let (entries, members): (Vec<Asset>, Vec<[u8; 32]>) =
			entries.iter().filter_map(member).unzip();
		match self.people.coinage.members_at(self.at, &members).await {
			Ok(loaded) => {
				let exponents =
					loaded.into_iter().map(|loaded| loaded.map(|(_instance, exponent)| exponent));
				entries.into_iter().zip(exponents).collect()
			},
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
		Some(EntryKeys { asset: entry.asset, member, alias })
	}

	async fn read_entries_of_exponent(
		&self,
		exponent: Exponent,
		entries: &[&AssetRecord],
	) -> Result<Vec<(Asset, ChainEntry)>, StorageWatchError> {
		let entries: Vec<EntryKeys> =
			entries.iter().filter_map(|entry| self.entry_keys(entry)).collect();
		let members: Vec<RingVrfPublicKey> =
			entries.iter().map(|entry| RingVrfPublicKey(entry.member)).collect();
		let inclusions = self.people.recycler_inclusions(self.at, exponent, &members).await?;
		let aliases = self.read_aliases(exponent, &entries, &inclusions).await?;
		let read = |(entry, inclusion): (&EntryKeys, Option<MemberInclusion>)| {
			let alias = aliases.get(&entry.alias).copied();
			(entry.asset, ChainEntry { inclusion, alias, unloaded_in_ring: None })
		};
		Ok(entries.iter().zip(inclusions).map(read).collect())
	}

	/// The state of the alias of each of `entries` that is in a ring, by alias. A free
	/// alias is missing.
	async fn read_aliases(
		&self,
		exponent: Exponent,
		entries: &[EntryKeys],
		inclusions: &[Option<MemberInclusion>],
	) -> Result<HashMap<[u8; 32], AliasState>, StorageWatchError> {
		let mut aliases_by_ring: BTreeMap<u32, Vec<[u8; 32]>> = BTreeMap::new();
		for (entry, inclusion) in entries.iter().zip(inclusions) {
			if let Some(MemberInclusion::Included { ring, .. }) = inclusion {
				aliases_by_ring.entry(ring.ring_index).or_default().push(entry.alias);
			}
		}
		let mut held_aliases = HashMap::new();
		for (index, aliases) in aliases_by_ring {
			let ring = RecyclerRing { exponent, index };
			let states = self.people.alias_states(self.at, ring, &aliases).await?;
			let states = aliases.into_iter().zip(states);
			held_aliases.extend(states.filter_map(|(alias, state)| Some((alias, state?))));
		}
		Ok(held_aliases)
	}
}
