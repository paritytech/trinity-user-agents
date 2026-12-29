//! When a failed attempt is built again, and how long a waiting transaction waits for a
//! missing input.

use core::time::Duration;

use crate::{
	coinage::{Snapshot, operation::Retry, registration::RecordFacts},
	durable::{DurableTxStatus, VerdictFailureKind},
};

/// How long a reclaim is tried once its coin exists.
const RECLAIM_DURATION: Duration = Duration::from_mins(5);

/// Whether an attempt that failed for `failure` at `now` is built again.
///
/// An expiry says nothing about the inputs, so the transaction is built again at any
/// time, and ends once an input is gone. Any other failure can repeat on the same inputs,
/// so the deadline ends it.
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

/// How long a waiting transaction waits for a missing input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitLimit {
	/// Until this time, in Unix seconds.
	Deadline(u64),
	/// Not at all. The transaction is built from the first look at its inputs, or
	/// it ends.
	FirstLook,
	/// Without a limit for now. It is a reclaim, and the transaction that creates its coin
	/// is still open. The minutes of the reclaim start once that one has ended.
	MintOpen,
	/// It has nothing to wait for. It is a reclaim, and the transaction that creates its
	/// coin failed for good, so the coin will never exist.
	MintFailed,
}

impl WaitLimit {
	/// Whether the transaction waits no longer at `now` for a missing input. Whoever asks
	/// has ended a [`MintFailed`](Self::MintFailed) transaction before, which has nothing to
	/// wait for.
	pub fn has_passed(self, now: u64) -> bool {
		match self {
			Self::Deadline(deadline) => now > deadline,
			Self::FirstLook => true,
			Self::MintOpen | Self::MintFailed => false,
		}
	}
}

/// Estimates when a block was built, from the current time and the finalized block at that
/// time.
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

/// How long the waiting transaction `facts`, which retries by `retry`, waits.
pub fn find_wait_limit(
	retry: Retry,
	facts: &RecordFacts,
	view: &Snapshot,
	clock: ChainClock,
) -> WaitLimit {
	match retry {
		Retry::Never => WaitLimit::FirstLook,
		Retry::Until(deadline) | Retry::UntilDispatched(deadline) => WaitLimit::Deadline(deadline),
		Retry::AfterMint { from } => match find_reclaim_start(from, facts, view, clock) {
			ReclaimStart::At(start) => WaitLimit::Deadline(reclaim_deadline(start)),
			ReclaimStart::MintOpen => WaitLimit::MintOpen,
			ReclaimStart::MintFailed => WaitLimit::MintFailed,
		},
	}
}

/// The retry rule that an attempt of `facts` is stored with.
///
/// [`is_retried`] sees only what is stored with the attempt, and not the coin. So the
/// attempt of a reclaim stores when its minutes started. While the mint is open, they have
/// not started before now.
pub fn retry_for_attempt(
	retry: Retry,
	facts: &RecordFacts,
	view: &Snapshot,
	clock: ChainClock,
) -> Retry {
	let Retry::AfterMint { from } = retry else { return retry };
	match find_reclaim_start(from, facts, view, clock) {
		ReclaimStart::At(start) => Retry::AfterMint { from: start },
		ReclaimStart::MintOpen | ReclaimStart::MintFailed => Retry::AfterMint { from: clock.now },
	}
}

/// When the minutes of a reclaim start.
enum ReclaimStart {
	/// At this time, in Unix seconds.
	At(u64),
	/// Not yet, because the transaction that creates the coin is still open.
	MintOpen,
	/// Never. The transaction that creates the coin failed for good.
	MintFailed,
}

/// When the minutes of the reclaim `facts` start, which was requested at `requested_at`.
///
/// They have to give the reclaim its full time, so they start at the latest of three times:
/// the request, the block that created the coin, and the first block that showed it here.
/// Before the coin existed nothing could be reclaimed.
fn find_reclaim_start(
	requested_at: u64,
	facts: &RecordFacts,
	view: &Snapshot,
	clock: ChainClock,
) -> ReclaimStart {
	let mut start = requested_at;
	for coin in &facts.assets.inputs {
		let first_seen = view.coin_observation(coin).and_then(|coin| coin.first_seen);
		start = first_seen.map_or(start, |seen| start.max(seen.at));
		let Some(mint) = view.registrations().creator(coin) else { continue };
		match mint.state.status {
			DurableTxStatus::Failure(_) => return ReclaimStart::MintFailed,
			DurableTxStatus::FinalizedSuccess { at } => {
				let minted_at = at.map(|block| clock.estimate_block_time(block.number));
				start = minted_at.map_or(start, |minted_at| start.max(minted_at));
			},
			DurableTxStatus::PendingSubmission |
			DurableTxStatus::Pending |
			DurableTxStatus::PendingSuccess { .. } => return ReclaimStart::MintOpen,
		}
	}
	ReclaimStart::At(start)
}

#[cfg(test)]
mod tests;
