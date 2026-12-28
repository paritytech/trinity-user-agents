//! [`ChainReads`]: what the chain shows for the assets of a pass at one head.

use std::collections::{HashMap, HashSet};

use crate::coinage::{
	Asset, Snapshot,
	asset_reader::{AssetReader, ChainEntry},
	chain::ChainCoin,
	ledger::AssetRecord,
	registration::RecordFacts,
};

/// What the chain showed at one head. An asset that could not be read is missing.
pub struct ChainReads {
	/// The coin at the account of each coin, or none where the account holds none.
	pub coins: HashMap<Asset, Option<ChainCoin>>,
	/// Whether each entry is in a ring, and whether it was unloaded.
	pub entries: HashMap<Asset, ChainEntry>,
	/// The exponent that each entry was loaded under, or none for one that the chain does
	/// not list.
	pub loaded_exponents: HashMap<Asset, Option<i8>>,
}

impl ChainReads {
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
			loaded_exponents: reader.read_loaded_exponents(&entries).await,
		}
	}
}
