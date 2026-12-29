//! [`HeadReads`]: what one head shows for the assets of a pass.

use std::collections::{HashMap, HashSet};

use crate::coinage::{
	Asset, Snapshot,
	asset_reader::{AssetReader, ChainEntry},
	chain::{ChainCoin, LoadedEntry},
	ledger::AssetRecord,
	registration::RecordFacts,
};

/// What the chain showed at one head. An asset that could not be read has no item in the
/// map. That is not the same as an item without a value, which means that the chain does not
/// hold the asset.
///
/// Both maps of entries are needed. The coinage pallet lists each entry since it was loaded,
/// also after it was unloaded, so it proves a load. Whether an entry can still be spent is
/// known from its ring, which the members pallet keeps, and from the alias in that ring.
pub struct HeadReads {
	/// The coin at the account of each coin.
	pub coins: HashMap<Asset, Option<ChainCoin>>,
	/// Whether each entry is in a ring, and whether it was unloaded.
	pub entries: HashMap<Asset, ChainEntry>,
	/// What was loaded with the key of each entry.
	pub loaded_entries: HashMap<Asset, Option<LoadedEntry>>,
}

impl HeadReads {
	/// Reads the inputs and outputs of `records` with `reader`.
	pub async fn read(reader: &AssetReader<'_>, records: &[&RecordFacts], view: &Snapshot) -> Self {
		let assets = records.iter().flat_map(|facts| facts.assets.inputs.iter());
		let assets = assets.chain(records.iter().flat_map(|facts| facts.assets.outputs.iter()));
		let assets: HashSet<Asset> = assets.copied().collect();
		let (entries, coins): (Vec<Asset>, Vec<Asset>) =
			assets.into_iter().partition(Asset::is_entry);
		let entries: Vec<AssetRecord> =
			entries.iter().filter_map(|entry| view.asset(entry)).copied().collect();
		Self {
			coins: reader.read_coins(&coins).await,
			entries: reader.read_entries(&entries).await,
			loaded_entries: reader.read_loaded_entries(&entries).await,
		}
	}
}
