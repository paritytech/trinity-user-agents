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
	/// Whether the transaction waits no longer at `now` for a missing input.
	pub fn has_passed(self, now: u64) -> bool {
		match self {
			Self::Deadline(deadline) => now > deadline,
			Self::FirstLook => true,
			Self::MintOpen | Self::MintFailed => false,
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
		Retry::AfterMint { from } => find_reclaim_limit(from, facts, view, clock),
	}
}

/// How long a reclaim waits that was requested at `from`. Its minutes start once the
/// coin exists, or at `from` if that is later. The coin exists since the block of its mint,
/// or since a block showed it first.
fn find_reclaim_limit(
	from: u64,
	facts: &RecordFacts,
	view: &Snapshot,
	clock: ChainClock,
) -> WaitLimit {
	let mut start = from;
	for coin in &facts.assets.inputs {
		let first_seen = view.coin_observation(coin).and_then(|coin| coin.first_seen);
		start = first_seen.map_or(start, |seen| start.max(seen.at));
		let Some(mint) = view.registrations().creator(coin) else { continue };
		match mint.state.status {
			DurableTxStatus::Failure(_) => return WaitLimit::MintFailed,
			DurableTxStatus::FinalizedSuccess { at } => {
				let minted_at = at.map(|block| clock.estimate_block_time(block.number));
				start = minted_at.map_or(start, |minted_at| start.max(minted_at));
			},
			DurableTxStatus::PendingSubmission |
			DurableTxStatus::Pending |
			DurableTxStatus::PendingSuccess { .. } => return WaitLimit::MintOpen,
		}
	}
	WaitLimit::Deadline(reclaim_deadline(start))
}

/// The retry rule that an attempt built at `now` is stored with. `limit` is the one of its
/// transaction.
///
/// [`is_retried`] sees only what is stored with the attempt, and not the coin. So the
/// attempt of a reclaim stores when its minutes started. While the mint is open, they have
/// not started before `now`.
pub fn retry_for_attempt(retry: Retry, limit: WaitLimit, now: u64) -> Retry {
	match (retry, limit) {
		(Retry::AfterMint { .. }, WaitLimit::Deadline(deadline)) => {
			Retry::AfterMint { from: deadline - RECLAIM_DURATION.as_secs() }
		},
		(
			Retry::AfterMint { .. },
			WaitLimit::MintOpen | WaitLimit::MintFailed | WaitLimit::FirstLook,
		) => Retry::AfterMint { from: now },
		(Retry::Until(_) | Retry::UntilDispatched(_) | Retry::Never, _) => retry,
	}
}

#[cfg(test)]
mod tests;
