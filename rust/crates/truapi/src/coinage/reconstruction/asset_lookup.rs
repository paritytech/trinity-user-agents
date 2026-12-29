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

#[async_trait::async_trait]
impl HoldingLookup for AssetLookup {
	type Key = IndexKeys;
	/// The coin and the entry of one index. It has neither when the layer cannot use what is
	/// there.
	type Holding = FoundAssets;

	async fn read_holdings(&self, keys: &[IndexKeys]) -> anyhow::Result<Vec<Option<FoundAssets>>> {
		let at = self.deps.choose_block().await?;
		let reads = try_join(self.read_coins(at.hash, keys), self.read_entries(at.hash, keys));
		let (coins, entries) = reads.await?;
		let found = |(coin, entry)| found_at_index(at, coin, entry);
		Ok(iter::zip(coins, entries).map(found).collect())
	}
}

/// What an index holds whose two keys have these uses, or none for an unused index.
fn found_at_index(
	at: HashAndNumber,
	coin: KeyUse<FoundCoin>,
	entry: KeyUse<FoundEntry>,
) -> Option<FoundAssets> {
	if coin.is_unused() && entry.is_unused() {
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
		let loaded = self.deps.people.coinage.members_at(at, &members).await?;
		let loaded: Vec<KeyUse<AssetRecord>> = iter::zip(keys, loaded)
			.map(|(index, loaded)| self.loaded_key_use(index.entry, loaded))
			.collect();
		let entries: Vec<AssetRecord> = loaded
			.iter()
			.filter_map(|key| if let KeyUse::Holds(entry) = key { Some(*entry) } else { None })
			.collect();
		let reader = AssetReader::new(&self.deps.people, at, &self.keys);
		let shown = reader.read_entries(&entries).await;
		loaded.into_iter().map(|key| self.entry_key_use(key, &shown)).collect()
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

	/// The use of a key, once `shown` tells what became of the loaded entries.
	fn entry_key_use(
		&self,
		loaded: KeyUse<AssetRecord>,
		shown: &HashMap<Asset, ChainEntry>,
	) -> anyhow::Result<KeyUse<FoundEntry>> {
		let entry = match loaded {
			KeyUse::Unused => return Ok(KeyUse::Unused),
			KeyUse::Unusable => return Ok(KeyUse::Unusable),
			KeyUse::Holds(entry) => entry,
		};
		let shown = shown.get(&entry.asset).context("a loaded entry could not be read")?;
		let read = EntryRead::from_chain_data(*shown, &self.params);
		Ok(match read {
			EntryRead::Absent | EntryRead::Unloaded(_) => KeyUse::Unused,
			EntryRead::Onboarding | EntryRead::Suspended | EntryRead::Included(_) => {
				KeyUse::Holds((entry, read))
			},
		})
	}
}
