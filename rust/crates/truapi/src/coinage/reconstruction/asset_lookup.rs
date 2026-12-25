//! [`AssetsAtBlock`]: what the keys of a scan hold at one finalized block.

use std::{collections::HashMap, iter, sync::Arc};

use anyhow::Context;
use futures::future;
use subxt::utils::H256;

use super::{ReconstructionDeps, index_keys::IndexKeys};
use crate::{
	coinage::{
		Asset, ChainParams, Exponent,
		assembly::AssetKeys,
		asset_reader::{AssetReader, UnloadedCounts},
		chain::CoinageChain,
		ledger::{AssetRecord, CoinRead, EntryRead, ReadOutcome},
	},
	gap_scan::HoldingLookup,
	runtime::membership::MembersReader,
};

/// The coin and the entry that a used index holds. Empty when the chain shows only a
/// coin or an entry that the layer cannot use, such as one of another coinage
/// instance. The seed did use the index then, so it does not count as empty.
pub struct FoundAssets(pub Vec<(AssetRecord, ReadOutcome)>);

/// What the chain shows at one key.
enum KeyUse {
	/// Nothing, or an entry that was unloaded.
	Unused,
	/// Something that the layer cannot use.
	Unusable,
	/// An asset of the layer.
	Held(AssetRecord, ReadOutcome),
}

impl FoundAssets {
	/// What an index holds whose two keys have these uses, or none for an empty index.
	fn at_index(coin: KeyUse, entry: KeyUse) -> Option<Self> {
		if matches!((&coin, &entry), (KeyUse::Unused, KeyUse::Unused)) {
			return None;
		}
		let held = |key| match key {
			KeyUse::Held(record, read) => Some((record, read)),
			KeyUse::Unused | KeyUse::Unusable => None,
		};
		Some(Self([coin, entry].into_iter().filter_map(held).collect()))
	}
}

/// Reads the coins and entries at the keys of a scan.
pub struct AssetsAtBlock {
	chain: Arc<dyn CoinageChain>,
	members: Arc<dyn MembersReader>,
	people_genesis: H256,
	at: H256,
	keys: AssetKeys,
	params: ChainParams,
}

impl AssetsAtBlock {
	/// Reads at the block `at` through the chain of `deps`.
	pub fn new(deps: &ReconstructionDeps, at: H256, keys: AssetKeys, params: ChainParams) -> Self {
		let (chain, members) = (deps.chain.clone(), deps.members.clone());
		Self { chain, members, people_genesis: deps.people_genesis, at, keys, params }
	}

	/// The use of the coin key at each index.
	async fn read_coins(&self, keys: &[IndexKeys]) -> anyhow::Result<Vec<KeyUse>> {
		let accounts: Vec<[u8; 32]> = keys.iter().map(|index| index.account).collect();
		let found = self.chain.coins_at(self.at, &accounts).await?;
		let reads = found.into_iter().map(|coin| CoinRead::from_chain_data(coin, &self.params));
		Ok(iter::zip(keys, reads).map(|(index, read)| coin_use(index.coin, read)).collect())
	}

	/// The use of the entry key at each index.
	///
	/// The keys alone do not tell whether an entry is still there. An unload names only
	/// the alias, so the key stays in its ring until the ring is cleaned up. The alias
	/// is therefore read for each key that was loaded.
	async fn read_entries(&self, keys: &[IndexKeys]) -> anyhow::Result<Vec<KeyUse>> {
		let members: Vec<[u8; 32]> = keys.iter().map(|index| index.member).collect();
		let loaded = self.chain.members_at(self.at, &members).await?;
		let loaded: Vec<LoadedKey> = iter::zip(keys, loaded)
			.map(|(index, loaded)| self.judge_loaded(index.entry, loaded))
			.collect();
		let entries: Vec<AssetRecord> = loaded.iter().filter_map(LoadedKey::entry).collect();
		let reads = self.reader().read_entries(&entries).await?.into_iter().collect();
		loaded.into_iter().map(|key| entry_use(key, &reads)).collect()
	}

	/// What the instance and the exponent that a key was loaded under say about `entry`.
	fn judge_loaded(&self, entry: Asset, loaded: Option<(u32, i8)>) -> LoadedKey {
		let Some((instance, exponent)) = loaded else { return LoadedKey::Never };
		let exponent = Exponent::from_chain(exponent, &self.params);
		match exponent.filter(|_| instance == self.params.config().instance) {
			Some(exponent) => LoadedKey::Entry(AssetRecord { asset: entry, exponent }),
			None => LoadedKey::Unusable,
		}
	}

	fn reader(&self) -> AssetReader<'_> {
		AssetReader {
			chain: &*self.chain,
			members: &*self.members,
			people_genesis: self.people_genesis,
			at: self.at,
			keys: &self.keys,
			params: &self.params,
			unloaded_counts: UnloadedCounts::Skip,
		}
	}
}

#[async_trait::async_trait]
impl HoldingLookup for AssetsAtBlock {
	type Key = IndexKeys;
	type Holding = FoundAssets;

	async fn read_holdings(&self, keys: &[IndexKeys]) -> anyhow::Result<Vec<Option<FoundAssets>>> {
		let reads = future::try_join(self.read_coins(keys), self.read_entries(keys));
		let (coins, entries) = reads.await?;
		let holdings = iter::zip(coins, entries);
		Ok(holdings.map(|(coin, entry)| FoundAssets::at_index(coin, entry)).collect())
	}
}

/// What the pallet knows about an entry's key.
enum LoadedKey {
	/// It was never loaded.
	Never,
	/// It was loaded under another instance, or under an exponent that the layer does
	/// not use.
	Unusable,
	/// It was loaded as an entry of the layer.
	Entry(AssetRecord),
}

impl LoadedKey {
	fn entry(&self) -> Option<AssetRecord> {
		match self {
			Self::Entry(entry) => Some(*entry),
			Self::Never | Self::Unusable => None,
		}
	}
}

/// The use of the key of `coin`, whose account shows `read`.
fn coin_use(coin: Asset, read: CoinRead) -> KeyUse {
	match read {
		CoinRead::Absent => KeyUse::Unused,
		CoinRead::OtherInstance => KeyUse::Unusable,
		CoinRead::Present(on_chain) => {
			let record = AssetRecord { asset: coin, exponent: on_chain.exponent };
			KeyUse::Held(record, ReadOutcome::Coin(read))
		},
	}
}

/// The use of an entry's key. `reads` hold what the block shows for each entry whose keys
/// could be derived.
fn entry_use(key: LoadedKey, reads: &HashMap<Asset, ReadOutcome>) -> anyhow::Result<KeyUse> {
	let entry = match key {
		LoadedKey::Never => return Ok(KeyUse::Unused),
		LoadedKey::Unusable => return Ok(KeyUse::Unusable),
		LoadedKey::Entry(entry) => entry,
	};
	let read = reads.get(&entry.asset).context("the keys of an entry could not be derived")?;
	Ok(match read {
		ReadOutcome::Entry(EntryRead::Absent | EntryRead::Unloaded(_)) => KeyUse::Unused,
		_ => KeyUse::Held(entry, read.clone()),
	})
}
