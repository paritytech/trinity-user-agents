//! [`UnloadQuotaTracker`]: the quota that the chain last showed, kept in memory.

use core::{
	sync::atomic::{AtomicU64, Ordering},
	time::Duration,
};
use std::sync::Arc;

use futures::lock::Mutex;

use super::{TokenId, UnloadQuota, token_period_number};
use crate::{
	coinage::{ChainParams, ledger::ReadFailed},
	time::within,
};

/// How long a read may take. Everybody who asks for the quota waits for it.
const READ_TIME_LIMIT: Duration = Duration::from_secs(10);

/// Reads the user's unload quota from the chain.
#[async_trait::async_trait]
pub trait UnloadQuotaSource: Send + Sync {
	/// The quota of `period` at the best block. None when no personhood ring holds the
	/// user. The source logs why a read failed.
	async fn read_quota(&self, period: u32) -> Result<Option<UnloadQuota>, ReadFailed>;
}

/// Keeps the last quota that the chain showed.
///
/// It reads the chain only when somebody asks and it has no quota of the current
/// period, or when [`read_again`](Self::read_again) asks for a new one. Each build of
/// an unload reads the tokens anyway and passes the result on with
/// [`record_build`](Self::record_build).
///
/// It answers none while the quota is not known. That does not mean that no token is
/// free.
pub struct UnloadQuotaTracker {
	source: Arc<dyn UnloadQuotaSource>,
	read_time_limit: Duration,
	/// Locked during a read, so that an older answer never replaces the one of a build.
	kept: Mutex<Option<UnloadQuota>>,
	/// How many reads have ended. A question that had to wait for the lock sees by it
	/// that a read has ended meanwhile, and shares its result.
	ended_reads: AtomicU64,
}

impl UnloadQuotaTracker {
	/// A tracker that has no quota yet and reads it from `source`.
	pub fn new(source: Arc<dyn UnloadQuotaSource>) -> Self {
		Self {
			source,
			read_time_limit: READ_TIME_LIMIT,
			kept: Mutex::new(None),
			ended_reads: AtomicU64::new(0),
		}
	}

	/// The quota of the period that contains `now`, in Unix seconds. Reads the chain when
	/// none is kept. After a failed read the next question reads again.
	pub async fn current_quota(&self, now: u64, params: &ChainParams) -> Option<UnloadQuota> {
		let period = token_period_number(now, params);
		let ended_reads = self.ended_reads.load(Ordering::Relaxed);
		let mut kept = self.kept.lock().await;
		if kept.as_ref().is_none_or(|quota| quota.period != period) {
			self.read_unless_shared(&mut kept, period, ended_reads).await;
		}
		kept.clone()
	}

	/// The same, but reads the chain also when a quota is kept.
	///
	/// The kept one can show too few tokens, for example after the user became a member
	/// of People. So this has to be called before an operation is refused, or waits for
	/// the next period, because of too few tokens.
	pub async fn read_again(&self, now: u64, params: &ChainParams) -> Option<UnloadQuota> {
		let period = token_period_number(now, params);
		let ended_reads = self.ended_reads.load(Ordering::Relaxed);
		let mut kept = self.kept.lock().await;
		self.read_unless_shared(&mut kept, period, ended_reads).await;
		kept.clone()
	}

	/// Replaces `kept` with a new read of `period`. Does nothing when another read has
	/// ended since `ended_reads` was counted, unless it read another period.
	async fn read_unless_shared(
		&self,
		kept: &mut Option<UnloadQuota>,
		period: u32,
		ended_reads: u64,
	) {
		let has_read_ended = self.ended_reads.load(Ordering::Relaxed) != ended_reads;
		if has_read_ended && kept.as_ref().is_none_or(|quota| quota.period == period) {
			return;
		}
		let read = within(self.read_time_limit, self.source.read_quota(period)).await;
		if read.is_none() {
			tracing::warn!(period, "the read of the unload quota took too long");
		}
		*kept = read.and_then(Result::ok).flatten();
		self.ended_reads.fetch_add(1, Ordering::Relaxed);
	}

	/// Replaces the kept quota with `quota`, which a build of unloads just read, and
	/// counts the tokens it `picked` from it as used. Ignores a quota of an earlier
	/// period than the kept one.
	///
	/// A record forgets the token of an attempt that ended, although the chain may
	/// have used it. So a picked token stays used here until the next read.
	pub async fn record_build(&self, mut quota: UnloadQuota, picked: &[TokenId]) {
		quota.used_slots.extend(picked.iter().map(|token| token.slot));
		let mut kept = self.kept.lock().await;
		if kept.as_ref().is_none_or(|kept| kept.period <= quota.period) {
			*kept = Some(quota);
		}
	}
}

#[cfg(test)]
mod tests;
