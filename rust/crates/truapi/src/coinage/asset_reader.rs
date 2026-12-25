//! [`AssetReader`]: what one block shows of coins and entries. F1 reads every
//! asset with it, C2 the inputs of a transaction it is about to decide, and F4
//! the entries a scan found.

use std::collections::{BTreeMap, HashMap};

use subxt::utils::H256;

use super::{
	Asset, ChainParams, Snapshot,
	assembly::{AssetKeys, chain_exponent},
	asset_reads::RingReads,
	chain::{AliasState, CoinageChain, recycler_collection},
	ledger::{AssetRecord, CoinRead, EntryRead, ReadOutcome},
};
use crate::runtime::membership::{MemberInclusion, MembersReader, RingVrfPublicKey};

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
	member: [u8; 32],
	alias: [u8; 32],
}

impl AssetReader<'_> {
	/// What the block shows for each of `assets`, whose entries `view` knows the
	/// denominations of. An asset whose read failed is missing.
	pub async fn read(&self, assets: &[Asset], view: &Snapshot) -> HashMap<Asset, ReadOutcome> {
		let (entries, coins): (Vec<Asset>, Vec<Asset>) =
			assets.iter().copied().partition(Asset::is_entry);
		let entries: Vec<AssetRecord> =
			entries.iter().filter_map(|entry| view.asset(entry)).copied().collect();
		let mut reads = self.read_entries(&entries).await;
		reads.extend(self.read_coins(&coins).await.unwrap_or_default());
		reads
	}

	/// What the block shows for each of `entries`. An entry whose read failed is
	/// missing.
	pub async fn read_entries(&self, entries: &[AssetRecord]) -> HashMap<Asset, ReadOutcome> {
		let mut reads = HashMap::new();
		for (exponent, entries) in self.derive_keys_by_exponent(entries) {
			let found = self.read_entries_of_exponent(exponent, &entries).await;
			reads.extend(found.unwrap_or_default());
		}
		reads
	}

	async fn read_coins(&self, coins: &[Asset]) -> Option<HashMap<Asset, ReadOutcome>> {
		let account = |coin: &Asset| match coin {
			Asset::PeerCoin(account) => Some(*account),
			Asset::Coin { .. } | Asset::Entry { .. } => self.keys.coin_account(coin).ok(),
		};
		let accounts: Vec<[u8; 32]> = coins.iter().map(account).collect::<Option<_>>()?;
		let found = self.chain.coins_at(self.at, &accounts).await.ok()?;
		let reads = found
			.into_iter()
			.map(|coin| ReadOutcome::Coin(CoinRead::from_chain_data(coin, self.params)));
		Some(coins.iter().copied().zip(reads).collect())
	}

	/// The keys of `entries`, by the exponent that the chain stores them under.
	fn derive_keys_by_exponent(&self, entries: &[AssetRecord]) -> BTreeMap<i8, Vec<EntryKeys>> {
		let mut groups: BTreeMap<i8, Vec<EntryKeys>> = BTreeMap::new();
		for AssetRecord { asset, exponent } in entries {
			if let (Ok(member), Ok(alias)) = (self.keys.member(asset), self.keys.alias(asset)) {
				let keys = EntryKeys { asset: *asset, member, alias };
				groups.entry(chain_exponent(*exponent)).or_default().push(keys);
			}
		}
		groups
	}

	/// What the block shows for `entries`, all of `exponent`. None when a read
	/// failed.
	async fn read_entries_of_exponent(
		&self,
		exponent: i8,
		entries: &[EntryKeys],
	) -> Option<Vec<(Asset, ReadOutcome)>> {
		let members: Vec<RingVrfPublicKey> =
			entries.iter().map(|entry| RingVrfPublicKey(entry.member)).collect();
		let inclusions = self.read_inclusions(exponent, &members).await?;
		let rings = group_aliases_by_ring(entries, &inclusions);
		let aliases = self.read_aliases(exponent, &rings).await?;
		let unloaded = self.read_unloaded_counts(exponent, rings.keys()).await;
		let read = |(entry, inclusion): (&EntryKeys, Option<MemberInclusion>)| {
			let ring = RingReads {
				alias: aliases.get(&entry.alias).copied(),
				unloaded: ring_index(inclusion).and_then(|ring| unloaded.get(&ring).copied()),
			};
			let read = EntryRead::from_chain_data(inclusion, ring, self.params);
			(entry.asset, ReadOutcome::Entry(read))
		};
		Some(entries.iter().zip(inclusions).map(read).collect())
	}

	/// Whether and where each of `members`, all of `exponent`, is in a ring. None
	/// when the read failed.
	async fn read_inclusions(
		&self,
		exponent: i8,
		members: &[RingVrfPublicKey],
	) -> Option<Vec<Option<MemberInclusion>>> {
		let collection = recycler_collection(self.params.config().instance, exponent);
		self.members
			.member_inclusions(self.people_genesis, self.at, collection, members)
			.await
			.ok()
	}

	/// The state of each alias in `rings`, which lists the aliases of each ring of
	/// `exponent`. A free alias is missing. None when a read failed.
	async fn read_aliases(
		&self,
		exponent: i8,
		rings: &BTreeMap<u32, Vec<[u8; 32]>>,
	) -> Option<HashMap<[u8; 32], AliasState>> {
		let mut found = HashMap::new();
		for (ring, aliases) in rings {
			let states = self.chain.aliases_at(self.at, exponent, *ring, aliases).await.ok()?;
			let held = aliases.iter().zip(states);
			found.extend(held.filter_map(|(alias, state)| Some((*alias, state?))));
		}
		Some(found)
	}

	/// How many aliases of each of `rings` of `exponent` are unloaded. A ring is
	/// missing when the runtime keeps no count for it, when its read failed, and
	/// when the counts are not asked for.
	async fn read_unloaded_counts(
		&self,
		exponent: i8,
		rings: impl Iterator<Item = &u32>,
	) -> HashMap<u32, u32> {
		let mut counts = HashMap::new();
		if self.unloaded_counts == UnloadedCounts::Skip {
			return counts;
		}
		for ring in rings {
			let count = self.chain.unloaded_at(self.at, exponent, *ring).await;
			counts.extend(count.ok().flatten().map(|count| (*ring, count)));
		}
		counts
	}
}

/// The aliases of the `entries` that `inclusions` show in a ring, by ring.
fn group_aliases_by_ring(
	entries: &[EntryKeys],
	inclusions: &[Option<MemberInclusion>],
) -> BTreeMap<u32, Vec<[u8; 32]>> {
	let mut rings: BTreeMap<u32, Vec<[u8; 32]>> = BTreeMap::new();
	for (entry, inclusion) in entries.iter().zip(inclusions) {
		if let Some(ring) = ring_index(*inclusion) {
			rings.entry(ring).or_default().push(entry.alias);
		}
	}
	rings
}

/// The index of the ring that lists the key.
fn ring_index(inclusion: Option<MemberInclusion>) -> Option<u32> {
	match inclusion? {
		MemberInclusion::Included { ring, .. } => Some(ring.ring_index),
		MemberInclusion::Onboarding | MemberInclusion::Suspended => None,
	}
}
