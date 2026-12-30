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
enum KeyUse<Found> {
	/// Nothing that is still there.
	Unused,
	/// Something that this layer cannot use, such as a coin of another coinage instance. The
	/// seed did use the key, so more used keys can follow.
	Unusable,
	/// An asset of this layer.
	Holds(Found),
}

impl<Found> KeyUse<Found> {
	fn is_unused(&self) -> bool {
		matches!(self, Self::Unused)
	}

	fn found(self) -> Option<Found> {
		match self {
			Self::Holds(found) => Some(found),
			Self::Unused | Self::Unusable => None,
		}
	}
}

type FoundCoin = (Asset, CoinOnChain);
type FoundEntry = (AssetRecord, EntryRead);

/// An index of a purse whose keys the seed has used. It has neither a coin nor an entry when this
/// layer cannot use what is there.
pub struct UsedIndex {
	/// The block that shows it.
	at: HashAndNumber,
	coin: Option<FoundCoin>,
	entry: Option<FoundEntry>,
}

impl UsedIndex {
	/// What the ledger has to record for the index, or none when there is nothing to record.
	pub fn to_found_assets(&self) -> Option<FoundAssets> {
		if self.coin.is_none() && self.entry.is_none() {
			return None;
		}
		let coins = self.coin.into_iter().collect();
		let entries = self.entry.into_iter().collect();
		Some(FoundAssets { at: self.at, coins, entries })
	}
}

#[async_trait::async_trait]
impl HoldingLookup for AssetLookup {
	type Key = IndexKeys;
	type Holding = UsedIndex;

	async fn read_holdings(&self, keys: &[IndexKeys]) -> anyhow::Result<Vec<Option<UsedIndex>>> {
		let at = self.deps.read_synced_finalized_block().await?;
		let reads = try_join(self.read_coins(at.hash, keys), self.read_entries(at.hash, keys));
		let (coins, entries) = reads.await?;
		let used = |(coin, entry)| used_index(at, coin, entry);
		Ok(iter::zip(coins, entries).map(used).collect())
	}
}

/// The index whose two keys have these uses, or none when neither was used.
fn used_index(
	at: HashAndNumber,
	coin: KeyUse<FoundCoin>,
	entry: KeyUse<FoundEntry>,
) -> Option<UsedIndex> {
	if coin.is_unused() && entry.is_unused() {
		return None;
	}
	Some(UsedIndex { at, coin: coin.found(), entry: entry.found() })
}

impl AssetLookup {
	/// Reads the chain of `deps`. `keys` are those of the scan.
	pub fn new(deps: Arc<ReconstructionDeps>, keys: AssetKeys, params: ChainParams) -> Self {
		Self { deps, keys, params }
	}

	/// The use of the coin key of each index.
	async fn read_coins(
		&self,
		at: H256,
		keys: &[IndexKeys],
	) -> anyhow::Result<Vec<KeyUse<FoundCoin>>> {
		let accounts: Vec<[u8; 32]> = keys.iter().map(|index| index.account).collect();
		let shown = self.deps.people.coinage.coins_at(at, &accounts).await?;
		let coins = iter::zip(keys, shown);
		Ok(coins.map(|(index, shown)| self.coin_key_use(index.coin, shown)).collect())
	}

	fn coin_key_use(&self, coin: Asset, shown: Option<ChainCoin>) -> KeyUse<FoundCoin> {
		match CoinRead::from_chain_data(shown, &self.params) {
			CoinRead::Absent => KeyUse::Unused,
			CoinRead::OtherInstance => KeyUse::Unusable,
			CoinRead::Present(on_chain) => KeyUse::Holds((coin, on_chain)),
		}
	}

	/// The use of the entry key of each index.
	///
	/// The coinage pallet lists each key that was ever loaded, also after the entry was
	/// unloaded. So the loaded ones are read again, with the state of their aliases.
	async fn read_entries(
		&self,
		at: H256,
		keys: &[IndexKeys],
	) -> anyhow::Result<Vec<KeyUse<FoundEntry>>> {
		let members: Vec<[u8; 32]> = keys.iter().map(|index| index.member).collect();
		let loaded_entries = self.deps.people.coinage.members_at(at, &members).await?;
		let key_uses: Vec<KeyUse<AssetRecord>> = iter::zip(keys, loaded_entries)
			.map(|(index, loaded)| self.loaded_key_use(index.entry, loaded))
			.collect();
		let entries: Vec<AssetRecord> = key_uses
			.iter()
			.filter_map(|key| if let KeyUse::Holds(entry) = key { Some(*entry) } else { None })
			.collect();
		let reader = AssetReader::new(&self.deps.people, at, &self.keys);
		let chain_entries = reader.read_entries(&entries).await;
		key_uses
			.into_iter()
			.map(|key| self.entry_key_use(key, &chain_entries))
			.collect()
	}

	/// The use of the key of `entry`, as far as the list of loaded keys tells it.
	fn loaded_key_use(&self, entry: Asset, loaded: Option<LoadedEntry>) -> KeyUse<AssetRecord> {
		let Some(loaded) = loaded else { return KeyUse::Unused };
		let exponent = Exponent::from_chain(loaded.exponent, &self.params);
		match exponent.filter(|_| loaded.instance == self.params.config().instance) {
			Some(exponent) => KeyUse::Holds(AssetRecord { asset: entry, exponent }),
			None => KeyUse::Unusable,
		}
	}

	/// The use of a key, once `chain_entries` tells what became of the loaded entries.
	fn entry_key_use(
		&self,
		key_use: KeyUse<AssetRecord>,
		chain_entries: &HashMap<Asset, ChainEntry>,
	) -> anyhow::Result<KeyUse<FoundEntry>> {
		let entry = match key_use {
			KeyUse::Unused => return Ok(KeyUse::Unused),
			KeyUse::Unusable => return Ok(KeyUse::Unusable),
			KeyUse::Holds(entry) => entry,
		};
		let chain_entry =
			chain_entries.get(&entry.asset).context("a loaded entry could not be read")?;
		let read = EntryRead::from_chain_data(*chain_entry, &self.params);
		Ok(match read {
			EntryRead::Absent | EntryRead::Unloaded(_) => KeyUse::Unused,
			EntryRead::Onboarding | EntryRead::Suspended | EntryRead::Included(_) => {
				KeyUse::Holds((entry, read))
			},
		})
	}
}
