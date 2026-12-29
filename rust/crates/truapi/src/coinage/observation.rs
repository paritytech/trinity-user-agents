//! Observation: stores what the best block shows for the coins and entries of the wallet.
//!
//! [`Observer::observe`] runs one round for each new block. A round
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

mod read_order;
mod round;

use std::{collections::HashMap, sync::Arc};

use futures::lock::Mutex;

use self::{
	read_order::ReadOrder,
	round::{AssetReads, ObservationRound, RequestedAssets},
};
use super::{
	Asset, ChainParams, Snapshot,
	assembly::{AssetKeys, DerivedKeys, KeysUnavailable, Seed},
	chain::PeopleChain,
	classification::is_settled,
	ledger::{AssetRecord, CoinRead},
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
	/// The recovery phrase's entropy, which names the accounts and keys to read.
	pub seed: Arc<dyn Seed>,
	/// The People chain, which runs the coinage pallet.
	pub people: PeopleChain,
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
///
/// An import does not wait for the round that runs. A number for each read keeps a slow round from
/// replacing what the import read at a newer block.
pub struct Observer {
	deps: ObserverDeps,
	/// Held for a whole round.
	running_round: Mutex<()>,
	/// Held only while a read chooses its block, and while one is stored.
	read_order: Mutex<ReadOrder>,
	/// The public keys that the rounds have derived.
	derived_keys: Arc<DerivedKeys>,
}

impl Observer {
	/// An observer over `deps`. The layer keeps one, because each has its own locks and
	/// derived keys.
	pub fn new(deps: ObserverDeps) -> Self {
		Self {
			deps,
			running_round: Mutex::default(),
			read_order: Mutex::default(),
			derived_keys: Arc::default(),
		}
	}

	/// Runs a round at the best block of this moment, and returns that block.
	pub async fn observe(
		&self,
		now: u64,
		params: &ChainParams,
	) -> Result<HashAndNumber, ObserveError> {
		let _running = self.running_round.lock().await;
		let round = self.open_round(now, params).await?;
		let keys =
			AssetKeys::load_with_derived(&*self.deps.seed, self.derived_keys.clone()).await?;
		let assets = find_changeable_assets(round.view());
		if round.is_node_behind() {
			// Nothing that such a node shows is evidence, so every read counts as failed.
			self.store(&round, assets, &AssetReads::default(), Vec::new()).await?;
			return Ok(round.best_block());
		}
		let reads = round.read_assets(&assets, &keys).await;
		let final_claims = round.find_final_claims(&reads.coins, &keys).await;
		self.store(&round, assets, &reads, final_claims).await?;
		round.wake_waiting_transactions(&reads);
		Ok(round.best_block())
	}

	/// Reads the peer coins at `accounts` once and stores what the best block shows.
	///
	/// An import calls it before it registers its claims. The denomination of each coin that is
	/// on chain already is then known, and the claims can be built without waiting for the
	/// next block. The import goes on without the read when it fails, because the next
	/// rounds read the coins of open claims anyway.
	pub async fn refresh_peer_coins(
		&self,
		accounts: &[[u8; 32]],
		now: u64,
		params: &ChainParams,
	) -> Result<(), ObserveError> {
		let round = match self.open_round(now, params).await {
			Err(ObserveError::Heads(_)) => return Ok(()),
			opened => opened?,
		};
		let best = round.best_block().hash;
		let Ok(found) = self.deps.people.coinage.coins_at(best, accounts).await else {
			return Ok(());
		};
		let peer_coins = accounts.iter().map(|account| Asset::PeerCoin(*account));
		let reads = found.into_iter().map(|coin| CoinRead::from_chain_data(coin, params));
		let coins: HashMap<Asset, CoinRead> = peer_coins.zip(reads).collect();
		let requested =
			RequestedAssets { coins: coins.keys().copied().collect(), entries: Vec::new() };
		let reads = AssetReads { coins, entries: HashMap::new() };
		self.store(&round, requested, &reads, Vec::new()).await
	}

	/// Chooses the block of a round, after that of every read before it.
	async fn open_round<'a>(
		&'a self,
		now: u64,
		params: &'a ChainParams,
	) -> Result<ObservationRound<'a>, ObserveError> {
		let mut order = self.read_order.lock().await;
		ObservationRound::open(&self.deps, order.begin_read(), now, params).await
	}

	/// Stores what `round` read for the `requested` assets, and the coins whose claim became
	/// final. Leaves out each coin that a newer read has stored meanwhile.
	///
	/// Only coins can have a newer read. An import reads no entries, and two rounds never
	/// run at the same time.
	async fn store(
		&self,
		round: &ObservationRound<'_>,
		mut requested: RequestedAssets,
		reads: &AssetReads,
		final_claims: Vec<Asset>,
	) -> Result<(), ObserveError> {
		let mut order = self.read_order.lock().await;
		requested.coins.retain(|coin| !order.has_newer_read(coin, round.read_number()));
		round.store(&requested, reads, final_claims).await?;
		order.record_stored(round.read_number(), requested.coins);
		Ok(())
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
