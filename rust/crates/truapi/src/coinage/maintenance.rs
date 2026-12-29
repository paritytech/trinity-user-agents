//! Maintenance: starts everything that is due at a moment.
//!
//! The host calls [`run_due`] at each block, and again after the time that the last call
//! named. One call
//!
//! 1. rescues entries whose ring ends soon, by unloading them into coins. Their value would be lost
//!    with the ring.
//! 2. recycles coins that are old, or that the policy wants to be recycled, into entries.
//! 3. runs the next phase of every open external payment, and the next step of every open top-up.
//! 4. deletes the secrets of peer coins whose claim has ended.
//!
//! Nothing about earlier calls is remembered, so it is safe to call [`run_due`] at any moment
//! and any number of times. It never waits for a transaction.

mod due_time;
mod recycling;
mod rescue;
mod sweeps;

use core::time::Duration;
use std::collections::BTreeSet;

use self::{due_time::find_next_due_time, sweeps::Sweeps};
use super::{
	Asset, PurseId, Snapshot,
	chain::CoinageChain,
	classification::{WalletFacts, is_settled},
	ledger::{self, Observed, stored_peer_claims},
	offload,
	operation::OpKey,
	registration::RecordFacts,
	start::StartContext,
	step_runner::StepRunner,
	top_up,
};
use crate::store::{Db, DbError};

/// What one call of [`run_due`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaintenanceReport {
	/// The operations that it started.
	pub started: Vec<OpKey>,
	/// The purses for which nobody can say yet what is due. An asset of theirs was never read,
	/// or the last read of it failed. Or a rescue is due and could not start, although a
	/// token is free or nobody knows how many are free.
	pub undecided_purses: Vec<PurseId>,
	/// How long the host may wait before the next call. Zero while a purse is undecided, and
	/// none when nothing becomes due by time alone.
	pub call_again_within: Option<Duration>,
}

/// Starts everything that is due at `now`. `chain` is read for the accounts that pay for open
/// top-ups.
///
/// Everything is planned on one state of the ledger. When two of the operations want the same
/// asset, the second one is refused and is planned again at the next block.
///
/// The sweeps use the unload quota only when it is known. This runs at each block, so it
/// would otherwise read the chain each time. An external payment reads the quota once more
/// before it waits for the next token period.
pub async fn run_due(
	context: &StartContext<'_>,
	store: &Db,
	chain: &dyn CoinageChain,
	now: u64,
) -> Result<MaintenanceReport, DbError> {
	let params = context.params;
	let view = store.read(ledger::snapshot).await?;
	let quota = context.quota_tracker.known_quota(now, params);
	let facts = WalletFacts { view: &view, quota: quota.as_ref(), now, params };

	let mut undecided = find_unobserved_purses(&view);
	let mut sweeps = Sweeps::new(context, store, facts);
	undecided.extend(sweeps.start_rescues().await?);
	sweeps.start_recyclings().await?;

	let runner = StepRunner { context, store, view: &view, now };
	offload::resume_due(&runner).await?;
	top_up::resume_due(&runner, chain).await?;

	let view = store.read(ledger::snapshot).await?;
	delete_ended_claim_secrets(store, &view).await?;
	let next_due_time = find_next_due_time(WalletFacts { view: &view, ..facts });
	let call_again_within = if undecided.is_empty() {
		next_due_time.map(|at| Duration::from_secs(at - now))
	} else {
		Some(Duration::ZERO)
	};
	let undecided_purses = undecided.into_iter().collect();
	Ok(MaintenanceReport { started: sweeps.into_started(), undecided_purses, call_again_within })
}

/// The purses with an asset that can still change and whose last read failed, or that was
/// never read. A purse that is being deleted counts as the one that it drains into.
fn find_unobserved_purses(view: &Snapshot) -> BTreeSet<PurseId> {
	let purses = view.purses().map(|purse| purse.id);
	purses
		.filter(|purse| view.assets(*purse).any(|record| lacks_a_read(&record.asset, view)))
		.map(|purse| view.resolve_purse(purse))
		.collect()
}

/// Whether nobody knows the state of `asset`, although a block could show it. An asset whose
/// transaction is still open does not count, because it may not exist yet.
fn lacks_a_read(asset: &Asset, view: &Snapshot) -> bool {
	let creator = view.registrations().creator(asset);
	let is_being_created = creator.is_some_and(RecordFacts::is_open);
	!is_up_to_date(asset, view) && !is_settled(asset, view) && !is_being_created
}

fn is_up_to_date(asset: &Asset, view: &Snapshot) -> bool {
	let observed = if asset.is_entry() {
		view.entry_observation(asset).map(|entry| entry.observation.observed)
	} else {
		view.coin_observation(asset).map(|coin| coin.observed)
	};
	observed == Some(Observed::UpToDate)
}

/// Deletes the stored secret of every claim that has ended for good. A newer claim of the
/// same coin has a secret of its own, which stays.
async fn delete_ended_claim_secrets(store: &Db, view: &Snapshot) -> Result<(), DbError> {
	let mut ended = store.read(stored_peer_claims).await?;
	ended.retain(|(claim, account)| has_claim_ended(claim, account, view));
	if ended.is_empty() {
		return Ok(());
	}
	store.write(move |tx| ledger::delete_peer_secrets(tx, &ended)).await
}

/// Whether the transaction of `claim` that takes the peer coin at `account` has a final
/// result. An import claims each coin in one transaction.
fn has_claim_ended(claim: &OpKey, account: &[u8; 32], view: &Snapshot) -> bool {
	let coin = Asset::PeerCoin(*account);
	let mut records = view.registrations().operation_records(claim);
	records.any(|facts| facts.assets.inputs.contains(&coin) && !facts.is_open())
}

#[cfg(test)]
mod tests;
