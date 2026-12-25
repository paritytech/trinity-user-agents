//! [`ChainKeys`]: the keys the chain knows the assets of a pass by.

use std::collections::{HashMap, HashSet};

use crate::coinage::{
	Asset, Snapshot,
	assembly::{AssetKeys, chain_exponent},
	registration::RecordFacts,
};

/// The account of every coin and the keys of every entry the pass's records
/// name.
pub struct ChainKeys {
	/// The account of each coin.
	pub accounts: HashMap<Asset, [u8; 32]>,
	/// The keys of each entry.
	pub entries: HashMap<Asset, EntryKeys>,
}

/// The keys the chain knows an entry by, and its exponent as the chain
/// stores it.
pub struct EntryKeys {
	/// The key that a ring lists it by.
	pub member: [u8; 32],
	/// The alias that marks it as unloaded.
	pub alias: [u8; 32],
	/// Its exponent.
	pub exponent: i8,
}

impl ChainKeys {
	/// The keys of the inputs and outputs of `records`. An asset whose keys cannot
	/// be derived is left out, so nothing is claimed from it.
	pub fn derive(records: &[&RecordFacts], view: &Snapshot, asset_keys: &AssetKeys) -> Self {
		let assets: HashSet<Asset> = records
			.iter()
			.flat_map(|facts| facts.assets.inputs.iter().chain(&facts.assets.outputs))
			.copied()
			.collect();
		let (entries, coins): (Vec<Asset>, Vec<Asset>) =
			assets.into_iter().partition(Asset::is_entry);
		let account = |coin| Some((coin, derive_coin_account(&coin, asset_keys)?));
		let entry_keys = |entry| Some((entry, derive_entry_keys(&entry, view, asset_keys)?));
		Self {
			accounts: coins.into_iter().filter_map(account).collect(),
			entries: entries.into_iter().filter_map(entry_keys).collect(),
		}
	}
}

/// The account of `coin`. A peer's coin is named by its account.
fn derive_coin_account(coin: &Asset, asset_keys: &AssetKeys) -> Option<[u8; 32]> {
	match coin {
		Asset::PeerCoin(account) => Some(*account),
		Asset::Coin { .. } | Asset::Entry { .. } => asset_keys.coin_account(coin).ok(),
	}
}

fn derive_entry_keys(entry: &Asset, view: &Snapshot, asset_keys: &AssetKeys) -> Option<EntryKeys> {
	Some(EntryKeys {
		member: asset_keys.member(entry).ok()?,
		alias: asset_keys.alias(entry).ok()?,
		exponent: chain_exponent(view.asset(entry)?.exponent),
	})
}
