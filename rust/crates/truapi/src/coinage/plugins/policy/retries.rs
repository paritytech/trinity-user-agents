//! When a failed attempt is built again, and the deadline that a waiting
//! transaction has.

use core::time::Duration;

use crate::{
	coinage::{Snapshot, ledger::Subject, operation::Retry, registration::RecordFacts},
	durable::{DurableTxStatus, VerdictFailureKind},
};

/// How long a reclaim is tried once its coin exists, as in both apps.
pub const RECLAIM_DURATION: Duration = Duration::from_mins(5);

/// Whether an attempt that failed for `failure` at `now` is built again
/// (invariant 3).
///
/// An expiry says nothing about the inputs, so the transaction is built again at
/// any time, and ends once an input is gone. Any other failure can repeat on
/// the same inputs, so the deadline ends it.
pub fn is_retried(retry: Retry, failure: VerdictFailureKind, now: u64) -> bool {
	let deadline = match retry {
		Retry::Never => return false,
		Retry::UntilDispatched(_) if failure == VerdictFailureKind::DispatchFailed => return false,
		Retry::Until(deadline) | Retry::UntilDispatched(deadline) => deadline,
		Retry::AfterMint { from } => reclaim_deadline(from),
	};
	failure == VerdictFailureKind::Expired || now <= deadline
}

fn reclaim_deadline(start: u64) -> u64 {
	start.saturating_add(RECLAIM_DURATION.as_secs())
}

/// How long a waiting transaction may wait for its inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Term {
	/// Until this time, in Unix seconds.
	Until(u64),
	/// Not at all. The transaction is built from the first look at its inputs, or
	/// it ends.
	FirstLook,
	/// The transaction that creates a coin of the reclaim is still open, so the
	/// minutes of the reclaim do not run.
	NotStarted,
	/// The transaction that creates a coin of the reclaim failed for good, so the
	/// coin will never exist.
	MintFailed,
}

impl Term {
	/// Whether the transaction waits no longer at `now` for an input that is
	/// absent.
	pub fn has_passed(self, now: u64) -> bool {
		match self {
			Self::Until(deadline) => now > deadline,
			Self::FirstLook => true,
			Self::NotStarted | Self::MintFailed => false,
		}
	}
}

/// What the age of a coin is measured with: the current time, and the finalized
/// block at that time.
#[derive(Clone, Copy, Debug)]
pub struct ChainClock {
	/// The current time, in Unix seconds.
	pub now: u64,
	/// The number of the finalized block.
	pub finalized: u64,
	/// The time between two blocks.
	pub block_time: Duration,
}

impl ChainClock {
	/// When block `number` was built, estimated from its distance to the
	/// finalized one.
	fn estimate_block_time(&self, number: u64) -> u64 {
		let blocks = self.finalized.saturating_sub(number);
		self.now.saturating_sub(blocks.saturating_mul(self.block_time.as_secs()))
	}
}

/// How long the waiting transaction `facts`, which retries by `retry`, may wait.
pub fn waiting_term(retry: Retry, facts: &RecordFacts, view: &Snapshot, clock: ChainClock) -> Term {
	match retry {
		Retry::Never => Term::FirstLook,
		Retry::Until(deadline) | Retry::UntilDispatched(deadline) => Term::Until(deadline),
		Retry::AfterMint { from } => reclaim_term(from, facts, view, clock),
	}
}

/// The term of a reclaim that was requested at `from`. Its minutes start once
/// every coin has been minted, or at `from` if that is later.
fn reclaim_term(from: u64, facts: &RecordFacts, view: &Snapshot, clock: ChainClock) -> Term {
	let mut start = from;
	for coin in &facts.assets.inputs {
		let first_seen = view
			.observation(&Subject::Asset(*coin))
			.and_then(|observation| observation.first_seen);
		start = start.max(first_seen.map_or(0, |first| first.at));
		let Some(mint) = view.registrations().creator(coin) else { continue };
		match mint.state.status {
			DurableTxStatus::Failure(_) => return Term::MintFailed,
			DurableTxStatus::FinalizedSuccess { at } => {
				start = start.max(at.map_or(0, |at| clock.estimate_block_time(at.number)));
			},
			DurableTxStatus::PendingSubmission |
			DurableTxStatus::Pending |
			DurableTxStatus::PendingSuccess { .. } => return Term::NotStarted,
		}
	}
	Term::Until(reclaim_deadline(start))
}

/// The retry policy that an attempt built at `now` is stored with, given the
/// `term` of its transaction. [`is_retried`] sees no other record, so a reclaim
/// stores when its minutes started. They have not started before `now` while
/// the mint is open.
pub fn retry_for_attempt(retry: Retry, term: Term, now: u64) -> Retry {
	match (retry, term) {
		(Retry::AfterMint { .. }, Term::Until(deadline)) => {
			Retry::AfterMint { from: deadline - RECLAIM_DURATION.as_secs() }
		},
		(Retry::AfterMint { .. }, Term::NotStarted | Term::MintFailed | Term::FirstLook) => {
			Retry::AfterMint { from: now }
		},
		(Retry::Until(_) | Retry::UntilDispatched(_) | Retry::Never, _) => retry,
	}
}

#[cfg(test)]
mod tests;
