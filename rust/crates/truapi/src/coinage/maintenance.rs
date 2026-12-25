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

/// When the default reconstruction becomes due (F4 invariant 5), in Unix
/// seconds; none when it is not needed. It is needed while the registry has
/// not been read since the layer started (`registry_read`), since only a
/// read tells whether it lists an installation not yet scanned, and while a
/// known installation's first scan has not completed. It is due one longest
/// validity window after the current installation was minted, so that every
/// transaction from before a wipe has landed or died first.
pub fn default_reconstruction_at(
	view: &Snapshot,
	params: &ChainParams,
	registry_read: bool,
) -> Option<u64> {
	let unscanned = view.installations().iter().any(|(_, progress)| !progress.first_scan_done);
	if registry_read && !unscanned {
		return None;
	}
	let config = params.config();
	let window = config.block_time.as_secs() * u64::from(config.longest_window);
	Some(view.started_at().unwrap_or(0) + window)
}

/// The open purse that a sweep of `asset` puts its outputs into. For an asset
/// under an earlier installation it is the main purse (B2 invariant 5).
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
