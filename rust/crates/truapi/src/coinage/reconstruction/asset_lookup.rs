//! [`AssetLookup`]: what the chain shows at the keys of a scan.

use std::{collections::HashMap, iter, sync::Arc};

use anyhow::Context;
use futures::future::try_join;
use subxt::utils::H256;

use super::{ReconstructionDeps, index_keys::IndexKeys};
use crate::{
	chain::HashAndNumber,
	coinage::{
		Asset, ChainParams, Exponent,
		assembly::AssetKeys,
		asset_reader::{AssetReader, ChainEntry},
		chain::{ChainCoin, LoadedEntry},
		ledger::{AssetRecord, CoinOnChain, CoinRead, EntryRead, FoundAssets},
	},
	gap_scan::HoldingLookup,
};

/// Reads the coins and entries at the keys of a scan.
///
/// Each batch is read at the finalized block of its moment, as in both apps. A scan can take
/// longer than a node keeps the state of one block.
pub struct AssetLookup {
	deps: Arc<ReconstructionDeps>,
	keys: AssetKeys,
	params: ChainParams,
}

/// What the chain shows at one key.
enum KeyContent<Found> {
	/// Nothing is there now. This includes an entry that was unloaded.
	Empty,
	/// Something that this layer cannot use, such as a coin of another coinage instance. The
	/// seed did use the key, so more used keys can follow.
	Unusable,
	/// An asset of this layer.
	Holds(Found),
}

impl<Found> KeyContent<Found> {
	fn is_empty(&self) -> bool {
		matches!(self, Self::Empty)
	}

	fn found(self) -> Option<Found> {
		match self {
			Self::Holds(found) => Some(found),
			Self::Empty | Self::Unusable => None,
		}
	}
}

#[async_trait::async_trait]
impl HoldingLookup for AssetLookup {
	type Key = IndexKeys;
	/// The coin and the entry of one index. Both are missing when the seed has used the index and
	/// this layer cannot use what is there.
	type Holding = FoundAssets;

	async fn read_holdings(&self, keys: &[IndexKeys]) -> anyhow::Result<Vec<Option<FoundAssets>>> {
		let at = self.deps.read_synced_finalized_block().await?;
		let reads = try_join(self.read_coins(at.hash, keys), self.read_entries(at.hash, keys));
		let (coins, entries) = reads.await?;
		let found = |(coin, entry)| found_at_index(at, coin, entry);
		Ok(iter::zip(coins, entries).map(found).collect())
	}
}

/// What the ledger can record for an index whose two keys hold this, or none for an empty index.
fn found_at_index(
	at: HashAndNumber,
	coin: KeyContent<(Asset, CoinOnChain)>,
	entry: KeyContent<(AssetRecord, EntryRead)>,
) -> Option<FoundAssets> {
	if coin.is_empty() && entry.is_empty() {
		return None;
	}
	let coins = coin.found().into_iter().collect();
	let entries = entry.found().into_iter().collect();
	Some(FoundAssets { at, coins, entries })
}

impl AssetLookup {
	/// Reads the chain of `deps`. `keys` are those of the scan.
	pub fn new(deps: Arc<ReconstructionDeps>, keys: AssetKeys, params: ChainParams) -> Self {
		Self { deps, keys, params }
	}

	/// What the coin key of each index holds.
	async fn read_coins(
		&self,
		at: H256,
		keys: &[IndexKeys],
	) -> anyhow::Result<Vec<KeyContent<(Asset, CoinOnChain)>>> {
		let accounts: Vec<[u8; 32]> = keys.iter().map(|index| index.account.0).collect();
		let shown = self.deps.people.coinage.coins_at(at, &accounts).await?;
		let coins = iter::zip(keys, shown);
		Ok(coins.map(|(index, shown)| self.coin_content(index.coin, shown)).collect())
	}

	fn coin_content(
		&self,
		coin: Asset,
		shown: Option<ChainCoin>,
	) -> KeyContent<(Asset, CoinOnChain)> {
		match CoinRead::from_chain_data(shown, &self.params) {
			CoinRead::Absent => KeyContent::Empty,
			CoinRead::OtherInstance => KeyContent::Unusable,
			CoinRead::Present(on_chain) => KeyContent::Holds((coin, on_chain)),
		}
	}

	/// What the entry key of each index holds.
	///
	/// The coinage pallet lists each key that was ever loaded, also after the entry was
	/// unloaded. So the usable ones are read again, with the state of their aliases.
	async fn read_entries(
		&self,
		at: H256,
		keys: &[IndexKeys],
	) -> anyhow::Result<Vec<KeyContent<(AssetRecord, EntryRead)>>> {
		let members: Vec<[u8; 32]> = keys.iter().map(|index| index.member).collect();
		let loaded_entries = self.deps.people.coinage.members_at(at, &members).await?;
		let usable: Vec<AssetRecord> = iter::zip(keys, &loaded_entries)
			.filter_map(|(index, loaded)| self.usable_entry(index.entry, (*loaded)?))
			.collect();
		let reader = AssetReader::new(&self.deps.people, at, &self.keys);
		let chain_entries = reader.read_entries(&usable).await;
		iter::zip(keys, loaded_entries)
			.map(|(index, loaded)| self.entry_content(index.entry, loaded, &chain_entries))
			.collect()
	}

	/// The `entry` that the pallet lists as `loaded`, or none when this layer cannot use it.
	fn usable_entry(&self, entry: Asset, loaded: LoadedEntry) -> Option<AssetRecord> {
		if loaded.instance != self.params.config().instance {
			return None;
		}
		let exponent = Exponent::from_chain(loaded.exponent, &self.params)?;
		Some(AssetRecord { asset: entry, exponent })
	}

	/// What the key of `entry` holds. `chain_entries` has every usable entry that could be read.
	fn entry_content(
		&self,
		entry: Asset,
		loaded: Option<LoadedEntry>,
		chain_entries: &HashMap<Asset, ChainEntry>,
	) -> anyhow::Result<KeyContent<(AssetRecord, EntryRead)>> {
		let Some(loaded) = loaded else { return Ok(KeyContent::Empty) };
		let Some(record) = self.usable_entry(entry, loaded) else {
			return Ok(KeyContent::Unusable);
		};
		let chain_entry = chain_entries
			.get(&entry)
			.with_context(|| format!("the loaded entry {entry:?} could not be read"))?;
		let read = EntryRead::from_chain_data(*chain_entry, &self.params);
		Ok(match read {
			EntryRead::Absent | EntryRead::Unloaded(_) => KeyContent::Empty,
			EntryRead::Onboarding | EntryRead::Suspended | EntryRead::Included(_) => {
				KeyContent::Holds((record, read))
			},
		})
	}
}
