//! Maintenance: starts everything that is due at a moment.
//!
//! The core calls [`run_due`] at each block, after
//! [`observe`](super::observation::Observer::observe), and again after the time that the last call
//! named. One call
//!
//! 1. rescues entries whose ring ends soon, by unloading them into coins. Their value would be lost
//!    with the ring.
//! 2. recycles coins that are old, or that the policy wants to be recycled, into entries.
//! 3. runs the next step of every open offload and of every open top-up.
//! 4. deletes the secrets of peer coins whose claim has ended.
//!
//! Nothing about earlier calls is remembered, so it is safe to call [`run_due`] at any moment
//! and any number of times. It never waits for a transaction.

mod claim_secrets;
mod due_time;
mod recycling;
mod rescue;
mod sweeps;
mod unread_purses;

use core::time::Duration;

use self::{
	claim_secrets::delete_ended_claim_secrets, due_time::find_next_due_time, sweeps::Sweeps,
	unread_purses::find_unread_purses,
};
use super::{
	PurseId, chain::CoinageChain, classification::WalletFacts, ledger, offload, operation::OpKey,
	start::StartContext, step_runner::StepRunner, top_up,
};
use crate::store::DbError;

/// What one call of [`run_due`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaintenanceReport {
	/// The operations that it started.
	pub started: Vec<OpKey>,
	/// The purses for which nobody can say yet what is due. An asset of theirs was never read,
	/// or the last read of it failed. Or a rescue is due and could not start, although a
	/// token is free or nobody knows how many are free.
	pub purses_to_check_again: Vec<PurseId>,
	/// How long the core may wait before the next call. Zero while a purse has to be checked
	/// again, and none when nothing becomes due by time alone.
	pub call_again_within: Option<Duration>,
}

/// Starts everything that is due at `now`. `chain` is read for the accounts that pay for open
/// top-ups.
///
/// Everything is planned on one state of the ledger. When two of the operations want the same
/// asset, the second one is refused and is planned again at the next block.
///
/// The sweeps use the unload quota only when it is known. This runs at each block, so it
/// would otherwise read the chain each time. An offload reads the quota once more before it
/// waits for the next token period.
pub async fn run_due(
	context: &StartContext<'_>,
	chain: &dyn CoinageChain,
	now: u64,
) -> Result<MaintenanceReport, DbError> {
	let StartContext { store, params, quota_tracker, .. } = *context;
	let view = store.read(ledger::snapshot).await?;
	let quota = quota_tracker.known_quota(now, params);
	let facts = WalletFacts { view: &view, quota: quota.as_ref(), now, params };

	let mut sweeps = Sweeps::new(context, facts);
	let mut purses_to_check_again = find_unread_purses(&view);
	purses_to_check_again.extend(sweeps.start_rescues().await?);
	sweeps.start_recyclings().await?;

	let runner = StepRunner { context, view: &view, now };
	offload::resume_due(&runner).await?;
	top_up::resume_due(&runner, chain).await?;

	let view_after_starts = store.read(ledger::snapshot).await?;
	delete_ended_claim_secrets(store, &view_after_starts).await?;
	let next_due_time = find_next_due_time(WalletFacts { view: &view_after_starts, ..facts });
	let must_check_again = !purses_to_check_again.is_empty();
	Ok(MaintenanceReport {
		started: sweeps.into_started(),
		purses_to_check_again: purses_to_check_again.into_iter().collect(),
		call_again_within: if must_check_again { Some(Duration::ZERO) } else { next_due_time },
	})
}

#[cfg(test)]
mod tests;
