//! F2 · Maintenance: everything due at an instant, started as the layer's
//! own operations.
//!
//! Two sweeps move value between its two forms: the rescue unloads entries
//! whose ring is about to expire, which is the only way an intact wallet
//! loses value (invariant 1), and the recycling turns coins into entries.
//! What one call starts depends only on the records (invariant 3), so the
//! entry point is safe to call at any frequency, and it never waits
//! (invariant 4).

mod due_time;
mod recycling;
mod rescue;
mod sweeps;

use core::time::Duration;
use std::collections::BTreeSet;

use self::{due_time::next_due_time, sweeps::Sweeps};
use super::{
	Asset, ChainParams, PurseId, Snapshot,
	chain::CoinageChain,
	classification::is_settled,
	ledger::{self, Observed, Subject, stored_peer_claims},
	offload,
	operation::OpKey,
	registration::RecordFacts,
	start::StartContext,
	top_up,
};
use crate::store::{Db, DbError};

/// What one call of the entry point did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Due {
	/// The operations it started.
	pub started: Vec<OpKey>,
	/// The purses for which it cannot tell what is due: an asset never
	/// observed, or observed with reads failing since, or a due rescue that
	/// could not start although a token is free (invariant 5).
	pub cannot_tell: Vec<PurseId>,
	/// How long the host may wait before calling again; zero while
	/// `cannot_tell` is not empty.
	pub call_again_within: Option<Duration>,
}

/// Runs everything due at `now`. `chain` is read for the account that pays for an
/// open top-up.
pub async fn run_due(
	context: &StartContext<'_>,
	store: &Db,
	chain: &dyn CoinageChain,
	now: u64,
) -> Result<Due, DbError> {
	let view = store.read(ledger::snapshot).await?;
	let mut sweeps = Sweeps::new(context, store, now);
	let unobserved = find_unobserved_purses(&view);
	let not_rescued = sweeps.start_rescues(&view).await?;
	sweeps.start_recyclings(&view).await?;
	offload::resume_due(context, store, now).await?;
	top_up::resume_due(context, store, chain, now).await?;
	let view = store.read(ledger::snapshot).await?;
	delete_ended_claim_secrets(store, &view).await?;
	let cannot_tell: Vec<PurseId> = unobserved.union(&not_rescued).copied().collect();
	let call_again_within = if cannot_tell.is_empty() {
		next_due_time(&view, now, context.params).map(|at| Duration::from_secs(at - now))
	} else {
		Some(Duration::ZERO)
	};
	Ok(Due { started: sweeps.into_started(), cannot_tell, call_again_within })
}

/// How long until the default reconstruction is due (F4 invariant 5): zero when it
/// is due now, and none when every earlier installation has had its first scan.
///
/// It is due once a finalized block is one longest validity window past the first
/// head this store observed. Every transaction from before a reinstall has landed or
/// died by then. A scan that reads a key before the transaction lands misses its
/// value, because no later scan reads the key again. The time counts the blocks that
/// are left, so it is a guess until it is zero. The reconstruction still refuses a node
/// whose finalized block is old, and is tried again at the next block.
pub fn time_until_default_reconstruction(
	view: &Snapshot,
	params: &ChainParams,
) -> Option<Duration> {
	let mut progress = view.installations().iter().map(|(_, progress)| progress);
	if progress.all(|progress| progress.first_scan_done) {
		return None;
	}
	let config = params.config();
	let finalized = view.finalized_since_first_head().unwrap_or(0);
	Some(config.block_time * config.longest_window.saturating_sub(finalized))
}

/// The open purse that a sweep of `asset` puts its outputs into.
fn owning_purse(view: &Snapshot, asset: &Asset) -> PurseId {
	view.holding_purse(asset)
		.map_or(PurseId::MAIN, |purse| view.resolve_purse(purse))
}

/// The purses with an asset that can still change and whose observation is missing
/// or whose reads have failed since.
fn find_unobserved_purses(view: &Snapshot) -> BTreeSet<PurseId> {
	view.all_assets()
		.map(|record| record.asset)
		.filter(|asset| !is_observed(asset, view) && !is_settled(asset, view))
		.filter(|asset| !is_being_minted(asset, view))
		.map(|asset| owning_purse(view, &asset))
		.collect()
}

fn is_observed(asset: &Asset, view: &Snapshot) -> bool {
	let observation = view.observation(&Subject::Asset(*asset));
	observation.is_some_and(|observation| matches!(observation.observed, Observed::At(_)))
}

fn is_being_minted(asset: &Asset, view: &Snapshot) -> bool {
	let creator = view.registrations().creator(asset);
	creator.is_some_and(|creator| !creator.has_failed() && !creator.has_finally_succeeded())
}

/// Deletes the stored secret of every claim that has ended for good. A newer claim
/// of the same coin has a secret of its own, which stays.
async fn delete_ended_claim_secrets(store: &Db, view: &Snapshot) -> Result<(), DbError> {
	let mut ended = store.read(stored_peer_claims).await?;
	ended.retain(|(claim, account)| has_claim_ended(claim, account, view));
	if ended.is_empty() {
		return Ok(());
	}
	store.write(move |tx| ledger::delete_peer_secrets(tx, &ended)).await
}

/// Whether the transaction of `claim` that takes the peer coin at `account` has a
/// final result. An import claims each coin in one transaction.
fn has_claim_ended(claim: &OpKey, account: &[u8; 32], view: &Snapshot) -> bool {
	let coin = Asset::PeerCoin(*account);
	let takes_coin = |facts: &&RecordFacts| facts.assets.inputs.contains(&coin);
	let mut taking = view.registrations().operation_records(claim).filter(takes_coin);
	taking.any(|facts| facts.has_failed() || facts.has_finally_succeeded())
}

#[cfg(test)]
mod tests;
