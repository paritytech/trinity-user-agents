//! [`ObservationRound`]: the reads at one best block, and the write that stores them.

mod changed_values;
mod final_claims;
pub mod waiting_transactions;

use std::collections::HashMap;

use futures::future::join;
use subxt::utils::H256;

use self::changed_values::find_changed_values;
use super::{ObserveError, ObserverDeps};
use crate::{
	chain::{HashAndNumber, Heads},
	coinage::{
		Asset, ChainParams, Snapshot,
		assembly::AssetKeys,
		asset_reader::AssetReader,
		ledger::{
			self, AssetRecord, BlockReads, CoinRead, EntryRead, ReadFailed, change_exponent,
			record_final_claims, record_observations,
		},
	},
};

/// The state that one round reads in.
///
/// The ledger is read before the heads. So the finalized block of the round is never older
/// than a final result that the ledger holds.
pub struct ObservationRound<'a> {
	deps: &'a ObserverDeps,
	/// The number of this read among all reads, see `ReadOrder`.
	read_number: u64,
	view: Snapshot,
	/// The finalized block, and the best block that the round reads at.
	heads: Heads,
	/// The current time, in Unix seconds.
	now: u64,
	params: &'a ChainParams,
}

/// The assets that a read asks the chain for.
pub struct RequestedAssets {
	/// The coins, also those of peers.
	pub coins: Vec<Asset>,
	/// The entries.
	pub entries: Vec<AssetRecord>,
}

/// What the best block shows. An asset that could not be read is missing.
#[derive(Default)]
pub struct AssetReads {
	/// What the account of each coin holds.
	pub coins: HashMap<Asset, CoinRead>,
	/// Where the key of each entry stands.
	pub entries: HashMap<Asset, EntryRead>,
}

impl<'a> ObservationRound<'a> {
	/// Reads the ledger and chooses the block of the read `read_number`.
	pub async fn open(
		deps: &'a ObserverDeps,
		read_number: u64,
		now: u64,
		params: &'a ChainParams,
	) -> Result<Self, ObserveError> {
		let view = deps.store.read(ledger::snapshot).await?;
		let heads = deps.people.coinage.heads().await?;
		Ok(Self { deps, read_number, view, heads, now, params })
	}

	/// The number of this read among all reads.
	pub fn read_number(&self) -> u64 {
		self.read_number
	}

	/// The ledger as the round found it.
	pub fn view(&self) -> &Snapshot {
		&self.view
	}

	/// The block that the round reads at.
	pub fn best_block(&self) -> HashAndNumber {
		self.heads.best
	}

	/// Whether the node still syncs, so that nothing it shows is evidence.
	pub fn is_node_behind(&self) -> bool {
		self.view.is_node_behind(self.heads.best.number, &self.deps.stack_run)
	}

	/// What the best block shows for `assets`.
	pub async fn read_assets(&self, assets: &RequestedAssets, keys: &AssetKeys) -> AssetReads {
		let best = self.heads.best.hash;
		let entry_reader = AssetReader::new(&self.deps.people, best, keys);
		let (coins, entries) = join(
			self.read_coins_at(best, &assets.coins, keys),
			entry_reader.read_entries(&assets.entries),
		)
		.await;
		let read = |(entry, found)| (entry, EntryRead::from_chain_data(found, self.params));
		AssetReads { coins, entries: entries.into_iter().map(read).collect() }
	}

	/// What the block `at` shows for `coins`. A coin that could not be read is missing.
	async fn read_coins_at(
		&self,
		at: H256,
		coins: &[Asset],
		keys: &AssetKeys,
	) -> HashMap<Asset, CoinRead> {
		let found = AssetReader::new(&self.deps.people, at, keys).read_coins(coins).await;
		let read = |(coin, found)| (coin, CoinRead::from_chain_data(found, self.params));
		found.into_iter().map(read).collect()
	}

	/// Stores what `reads` show for the `requested` assets, and that the claims of
	/// `final_claims` are final. Changes the value of each own coin that the chain shows with
	/// another one. All of that is one store transaction. An asset that is missing in `reads`
	/// is stored as one whose read failed.
	pub async fn store(
		&self,
		requested: &RequestedAssets,
		reads: &AssetReads,
		final_claims: Vec<Asset>,
	) -> Result<(), ObserveError> {
		let coin = |coin: &Asset| (*coin, reads.coins.get(coin).copied().ok_or(ReadFailed));
		let entry = |entry: &AssetRecord| {
			(entry.asset, reads.entries.get(&entry.asset).copied().ok_or(ReadFailed))
		};
		let block_reads = BlockReads {
			at: self.heads.best,
			finalized: self.heads.finalized.number,
			run: self.deps.stack_run.clone(),
			coins: requested.coins.iter().map(coin).collect(),
			entries: requested.entries.iter().map(entry).collect(),
		};
		let changed_values = find_changed_values(&self.view, &reads.coins);
		let (now, ring_page_size) = (self.now, self.params.config().ring_page_size);
		let write = self.deps.store.write(move |tx| {
			record_observations(tx, &block_reads, now, ring_page_size)?;
			for (coin, exponent) in &changed_values {
				change_exponent(tx, coin, *exponent)?;
			}
			record_final_claims(tx, &final_claims, now)
		});
		Ok(write.await?)
	}
}
