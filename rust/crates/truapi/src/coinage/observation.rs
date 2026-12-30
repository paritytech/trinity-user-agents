//! Observation: stores what the best block shows for the coins and entries of the wallet.
//!
//! The core calls [`Observer::observe`] for each new block, and
//! [`run_due`](super::maintenance::run_due) after it. One call of `observe` is a round. It
//!
//! 1. reads the ledger and then chooses the best block, at which it reads everything,
//! 2. reads each coin and entry that can still change, and the peer coins of open claims,
//! 3. finds the handed-out coins that their payees have claimed for good, for which it also reads
//!    the finalized block,
//! 4. stores all of that in one store transaction, and the value of an own coin where the chain
//!    shows another one than the ledger has,
//! 5. wakes the waiting transactions whose input arrived.
//!
//! A round stores what it saw and concludes nothing from it. For example, an empty account can
//! mean that a coin was spent, or that it was not created yet. A read that failed is stored as
//! failed, never as absent.
//!
//! The free unload tokens are no part of a round. The
//! [`UnloadQuotaTracker`](super::tokens::UnloadQuotaTracker) reads them when somebody needs them.

mod round;

use std::{collections::HashMap, sync::Arc};

use futures::lock::Mutex;

use self::round::{AssetReads, ObservationRound, RequestedAssets};
use super::{
	Asset, ChainParams, Snapshot,
	assembly::{CachedAssetKeys, KeysUnavailable},
	chain::CoinageChainReader,
	classification::is_settled,
	ledger::{AssetRecord, BlockReads, CoinRead, record_observations},
};
use crate::{
	chain::{HashAndNumber, StorageWatchError},
	durable::DurableTxEngine,
	platform::StackRun,
	store::{Db, DbError},
};

/// What observation reads, writes and wakes.
pub struct ObserverDeps {
	/// The shared store.
	pub store: Db,
	/// The keys that name the accounts and entries to read.
	pub keys: CachedAssetKeys,
	/// The People chain, which runs the coinage pallet.
	pub chain: CoinageChainReader,
	/// The run of the stack that the People chain belongs to.
	pub stack_run: StackRun,
	/// The durability layer, whose waiting transactions a round wakes.
	pub engine: Arc<DurableTxEngine>,
}

/// Why a block was not observed.
#[must_use]
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
pub enum ObserveError {
	/// The keys of the assets cannot be derived now.
	Keys(KeysUnavailable),
	/// The chain's heads could not be read.
	#[display("the chain's heads could not be read: {_0}")]
	Heads(StorageWatchError),
	/// The store failed.
	Store(DbError),
}

/// Reads the chain for the ledger, one round at a time.
pub struct Observer {
	deps: ObserverDeps,
	/// Held for a whole round. An older round that ends later would replace what a newer one
	/// has stored.
	running_round: Mutex<()>,
}

impl Observer {
	/// An observer over `deps`. The layer keeps one, so that only one round runs.
	pub fn new(deps: ObserverDeps) -> Self {
		Self { deps, running_round: Mutex::default() }
	}

	/// Runs a round at the best block of this moment, and returns that block.
	pub async fn observe(
		&self,
		now: u64,
		params: &ChainParams,
	) -> Result<HashAndNumber, ObserveError> {
		let _running = self.running_round.lock().await;
		let round = ObservationRound::open(&self.deps, now, params).await?;
		let assets = find_changeable_assets(round.view());
		if round.is_node_behind() {
			// The node still syncs, so what it shows as absent can be there. The stored values
			// stay, and are marked as out of date.
			round.store(&AssetReads::all_failed(&assets), Vec::new()).await?;
			return Ok(round.best_block());
		}
		let keys = self.deps.keys.load().await?;
		let reads = round.read_assets(&assets, &keys).await;
		let final_claims = round.find_final_claims(&reads, &keys).await;
		round.store(&reads, final_claims).await?;
		round.wake_waiting_transactions(&reads);
		Ok(round.best_block())
	}

	/// Reads the peer coins at `accounts` once and stores what the best block shows.
	///
	/// An import calls it before it registers its claims. The denomination of each coin that is
	/// on chain already is then known, and the claims can be built without waiting for the
	/// next block. The import goes on without the read when it fails, because the next
	/// rounds read the coins of open claims anyway.
	///
	/// It does not wait for the round that runs. Both read the same coin only when another
	/// claim of it is open. If the older read is stored last, the next round replaces it.
	pub async fn refresh_peer_coins(
		&self,
		accounts: &[[u8; 32]],
		now: u64,
		params: &ChainParams,
	) -> Result<(), DbError> {
		let reads = match self.read_peer_coins(accounts, params).await {
			Ok(reads) => reads,
			Err(error) => {
				tracing::debug!(%error, "the coins of an import could not be read yet");
				return Ok(());
			},
		};
		let ring_page_size = params.config().ring_page_size;
		let write = self.deps.store.write(move |tx| {
			record_observations(tx, &reads, now, ring_page_size)?;
			Ok(())
		});
		write.await
	}

	/// What the best block shows at `accounts`.
	async fn read_peer_coins(
		&self,
		accounts: &[[u8; 32]],
		params: &ChainParams,
	) -> Result<BlockReads, StorageWatchError> {
		let ObserverDeps { chain, stack_run, .. } = &self.deps;
		let heads = chain.coinage.heads().await?;
		let found = chain.coinage.coins_at(heads.best.hash, accounts).await?;
		let peer_coins = accounts.iter().map(|account| Asset::PeerCoin(*account));
		let reads = found.into_iter().map(|coin| Ok(CoinRead::from_chain_data(coin, params)));
		Ok(BlockReads {
			at: heads.best,
			finalized: heads.finalized.number,
			run: stack_run.clone(),
			coins: peer_coins.zip(reads).collect(),
			entries: HashMap::new(),
		})
	}
}

/// The coins and entries of the layer that a block can still change, and the peer coins
/// that an open claim takes.
fn find_changeable_assets(view: &Snapshot) -> RequestedAssets {
	let changeable = view.all_assets().filter(|record| !is_settled(&record.asset, view));
	let (entries, coins): (Vec<AssetRecord>, Vec<AssetRecord>) =
		changeable.copied().partition(|record| record.asset.is_entry());
	let records = view.registrations().records();
	let claimed_coins = records
		.filter(|facts| facts.is_open())
		.flat_map(|facts| facts.assets.inputs.iter().copied())
		.filter(|input| matches!(input, Asset::PeerCoin(_)));
	let coins = coins.iter().map(|record| record.asset).chain(claimed_coins).collect();
	RequestedAssets { coins, entries }
}

#[cfg(test)]
mod tests;
