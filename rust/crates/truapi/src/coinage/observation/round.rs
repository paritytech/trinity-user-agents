//! [`ObservationRound`]: the reads at one best block, and the write that stores them.

mod changed_values;
mod final_claims;
mod waiting_transactions;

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
			self, AssetRecord, BlockReads, CoinRead, EntryRead, ReadFailed, RecordedReads,
			change_exponent, record_final_claims, record_observations,
		},
	},
};

/// The state that one round reads in.
///
/// The ledger is read before the heads. So the finalized block of the round is never older
/// than a final result that the ledger holds.
pub struct ObservationRound<'a> {
	deps: &'a ObserverDeps,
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

/// What the best block shows for each requested asset, or that the read of it failed.
pub struct AssetReads {
	/// What the account of each coin holds.
	pub coins: HashMap<Asset, Result<CoinRead, ReadFailed>>,
	/// Where the key of each entry stands.
	pub entries: HashMap<Asset, Result<EntryRead, ReadFailed>>,
}

impl AssetReads {
	/// The reads of `assets` when none of them returned.
	pub fn all_failed(assets: &RequestedAssets) -> Self {
		let coins = assets.coins.iter().map(|coin| (*coin, Err(ReadFailed))).collect();
		let entries = assets.entries.iter().map(|entry| (entry.asset, Err(ReadFailed))).collect();
		Self { coins, entries }
	}

	/// What the account of `coin` holds. None when the read of it failed.
	pub fn coin(&self, coin: &Asset) -> Option<&CoinRead> {
		self.coins.get(coin)?.as_ref().ok()
	}

	/// The coins whose read returned, with what it showed.
	pub fn shown_coins(&self) -> impl Iterator<Item = (&Asset, &CoinRead)> {
		self.coins.iter().filter_map(|(coin, read)| Some((coin, read.as_ref().ok()?)))
	}

	/// The entries whose read returned, with what it showed.
	pub fn shown_entries(&self) -> HashMap<Asset, EntryRead> {
		self.entries
			.iter()
			.filter_map(|(entry, read)| Some((*entry, read.ok()?)))
			.collect()
	}
}

impl<'a> ObservationRound<'a> {
	/// Reads the ledger and chooses the block of the round.
	pub async fn open(
		deps: &'a ObserverDeps,
		now: u64,
		params: &'a ChainParams,
	) -> Result<Self, ObserveError> {
		let view = deps.store.read(ledger::snapshot).await?;
		let heads = deps.people.coinage.heads().await?;
		Ok(Self { deps, view, heads, now, params })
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
		let read = |entry: &AssetRecord| {
			let found = entries.get(&entry.asset).copied().ok_or(ReadFailed);
			(entry.asset, found.map(|found| EntryRead::from_chain_data(found, self.params)))
		};
		AssetReads { coins, entries: assets.entries.iter().map(read).collect() }
	}

	/// What the block `at` shows for each of `coins`.
	async fn read_coins_at(
		&self,
		at: H256,
		coins: &[Asset],
		keys: &AssetKeys,
	) -> HashMap<Asset, Result<CoinRead, ReadFailed>> {
		let found = AssetReader::new(&self.deps.people, at, keys).read_coins(coins).await;
		let read = |coin: &Asset| {
			let found = found.get(coin).copied().ok_or(ReadFailed);
			(*coin, found.map(|found| CoinRead::from_chain_data(found, self.params)))
		};
		coins.iter().map(read).collect()
	}

	/// Stores what `reads` show, and that the claims of `final_claims` are final. Changes the
	/// value of each own coin that the chain shows with another one. All of that is one store
	/// transaction.
	pub async fn store(
		&self,
		reads: &AssetReads,
		final_claims: Vec<Asset>,
	) -> Result<(), ObserveError> {
		let block_reads = BlockReads {
			at: self.heads.best,
			finalized: self.heads.finalized.number,
			run: self.deps.stack_run.clone(),
			coins: reads.coins.clone(),
			entries: reads.entries.clone(),
		};
		let changed_values = find_changed_values(&self.view, reads);
		let (now, ring_page_size) = (self.now, self.params.config().ring_page_size);
		let write = self.deps.store.write(move |tx| {
			// An import can have seen a higher finalized block meanwhile. The node of this round
			// is behind then, and its reads prove nothing.
			let recorded = record_observations(tx, &block_reads, now, ring_page_size)?;
			if recorded == RecordedReads::AsFailed {
				return Ok(());
			}
			for (coin, exponent) in &changed_values {
				change_exponent(tx, coin, *exponent)?;
			}
			record_final_claims(tx, &final_claims, now)
		});
		Ok(write.await?)
	}
}
