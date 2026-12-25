//! F1 · Observation: B2's record of what the chain shows, kept current at each
//! new best block.
//!
//! F1 stores facts, never a verdict (invariant 4): an empty account is
//! evidence, and only the durability layer concludes from it (invariant 2).
//! Every value of a round is read at one best block (invariant 5), and a read
//! that failed reaches B2 as failed, never as absent. Only the final claim of a
//! handed-out coin also needs a read at the finalized block.

mod final_claims;
mod import_outputs;
mod read_order;
mod round;
mod token_supply;
mod wait_tags;

use std::{collections::HashMap, sync::Arc};

use futures::{future::join, lock::Mutex};
use subxt::utils::H256;

use self::{
	read_order::ReadOrder,
	round::{Findings, Round},
};
use super::{
	Asset, ChainParams, Snapshot,
	assembly::{AssetKeys, DerivedKeys},
	chain::CoinageChain,
	classification::is_settled,
	ledger::{CoinRead, ReadOutcome, Subject},
	plugins::{PersonhoodSource, Seed},
};
use crate::{
	chain::HashAndNumber,
	durable::DurableTxEngine,
	platform::StackRun,
	runtime::{load_vrf, membership::MembersReader},
	store::{Db, DbError},
};

/// What observation reads, writes and wakes.
pub struct ObserverDeps {
	/// The shared store.
	pub store: Db,
	/// The recovery phrase's entropy, which names the accounts and keys read.
	pub seed: Arc<dyn Seed>,
	/// Reads of the coinage pallet, which the People chain runs.
	pub chain: Arc<dyn CoinageChain>,
	/// Reads of the members pallet of the People chain, which holds the recycler
	/// rings and the rings of the personhood collections.
	pub members: Arc<dyn MembersReader>,
	/// The People chain's genesis.
	pub people_genesis: H256,
	/// The run of the stack that the People chain belongs to.
	pub stack_run: StackRun,
	/// The person whose free tokens the layer spends.
	pub personhood: Arc<dyn PersonhoodSource>,
	/// The durability layer, whose waiting transactions a round wakes.
	pub engine: Arc<DurableTxEngine>,
}

/// Why a block was not observed.
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
pub enum ObserveError {
	/// The seed or the ring-VRF operations are unavailable.
	#[display("the keys are unavailable")]
	Keys,
	/// The chain's heads could not be read.
	#[display("the chain's heads could not be read")]
	Heads,
	/// The store failed.
	Store(DbError),
}

/// Reads the chain for the ledger, one round at a time.
///
/// An import does not wait for the running round. [`ReadOrder`] keeps a slow round from
/// replacing what a newer block showed.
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
	/// An observer over `deps`. The layer has one, because each has its own locks.
	pub fn new(deps: ObserverDeps) -> Self {
		Self {
			deps,
			running_round: Mutex::default(),
			read_order: Mutex::default(),
			derived_keys: Arc::default(),
		}
	}

	/// Runs a round at the best block of this moment, and returns that block.
	///
	/// It reads every coin and entry that can still change, the peer coins of open
	/// claims, and the unload tokens of the current period. It stores them in one
	/// store transaction, and then wakes the transactions that waited for one of
	/// these inputs.
	pub async fn observe(
		&self,
		now: u64,
		params: &ChainParams,
	) -> Result<HashAndNumber, ObserveError> {
		let _running = self.running_round.lock().await;
		let round = self.open_round(now, params).await?;
		let keys = self.load_keys().await?;
		let assets = find_observed_assets(&round.view);
		let (found, token_supply) =
			join(round.read_assets(&assets, &keys), round.read_token_supply(&self.derived_keys))
				.await;
		let final_claims = round.find_final_claims(&found, &keys).await;
		let import_outputs = round.find_corrected_import_outputs(&found);
		let mut reads = asset_reads(&assets, &found);
		reads.extend(token_supply);
		self.store(&round, Findings { reads, final_claims, import_outputs }).await?;
		round.fire_wait_tags(&found);
		Ok(round.heads.best)
	}

	/// Reads the peer coins at `accounts` once and stores what the best block shows.
	/// An import calls it before it registers its claims. It then knows the
	/// denomination of each coin that is there, and C2 can build the claims without
	/// waiting for the next block. It does not wait for a running round either.
	///
	/// A failed read stores nothing and is no error, because F1 reads the coins again
	/// once their claims are registered.
	pub async fn refresh_peer_coins(
		&self,
		accounts: &[[u8; 32]],
		now: u64,
		params: &ChainParams,
	) -> Result<(), ObserveError> {
		let round = match self.open_round(now, params).await {
			Err(ObserveError::Heads) => return Ok(()),
			opened => opened?,
		};
		let best = round.heads.best.hash;
		let Ok(coins) = self.deps.chain.coins_at(best, accounts).await else { return Ok(()) };
		let read = |(account, coin): (&[u8; 32], _)| {
			let read = ReadOutcome::Coin(CoinRead::from_chain_data(coin, params));
			(Subject::Asset(Asset::PeerCoin(*account)), read)
		};
		let reads = accounts.iter().zip(coins).map(read).collect();
		self.store(&round, Findings { reads, ..Findings::default() }).await
	}

	/// Chooses the block of a round, after that of every read before it.
	async fn open_round<'a>(
		&'a self,
		now: u64,
		params: &'a ChainParams,
	) -> Result<Round<'a>, ObserveError> {
		let mut order = self.read_order.lock().await;
		Round::open(&self.deps, order.open_next(), now, params).await
	}

	/// Stores what `round` found, except for what a later read has stored already.
	async fn store(&self, round: &Round<'_>, findings: Findings) -> Result<(), ObserveError> {
		let mut order = self.read_order.lock().await;
		let reads = order.drop_outdated(round.position, findings.reads);
		let subjects: Vec<Subject> = reads.iter().map(|(subject, _)| *subject).collect();
		round.store(Findings { reads, ..findings }).await?;
		order.record_stored(round.position, subjects);
		Ok(())
	}

	async fn load_keys(&self) -> Result<AssetKeys, ObserveError> {
		let entropy = self.deps.seed.entropy().ok_or(ObserveError::Keys)?;
		let vrf = load_vrf().await.map_err(|_| ObserveError::Keys)?;
		Ok(AssetKeys::with_derived(entropy, vrf, self.derived_keys.clone()))
	}
}

/// The coins and entries of the layer that are not settled, and the peer coins
/// that an open claim takes.
fn find_observed_assets(view: &Snapshot) -> Vec<Asset> {
	let own = view
		.all_assets()
		.map(|record| record.asset)
		.filter(|asset| !is_settled(asset, view));
	let open = view
		.registrations()
		.records()
		.filter(|facts| !facts.has_failed() && !facts.has_finally_succeeded());
	let claimed = open
		.flat_map(|facts| &facts.assets.inputs)
		.copied()
		.filter(|input| matches!(input, Asset::PeerCoin(_)));
	own.chain(claimed).collect()
}

/// The read of each of `assets`, which counts as failed when `found` has none.
fn asset_reads(
	assets: &[Asset],
	found: &HashMap<Asset, ReadOutcome>,
) -> Vec<(Subject, ReadOutcome)> {
	let read = |asset: &Asset| {
		let read = found.get(asset).cloned().unwrap_or(ReadOutcome::Failed);
		(Subject::Asset(*asset), read)
	};
	assets.iter().map(read).collect()
}

#[cfg(test)]
mod tests;
