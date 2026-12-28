//! [`UnloadQuotaTracker`]: the quota that the chain last showed, kept in memory.

use core::{
	sync::atomic::{AtomicU64, Ordering},
	time::Duration,
};
use std::sync::Arc;

use futures::lock::Mutex as AsyncMutex;
use parking_lot::Mutex;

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
	/// The quota of `period` at the best block. That no personhood ring holds the user is
	/// an answer too, see [`UnloadQuota::member_tokens`]. The source logs why a read
	/// failed.
	async fn read_quota(&self, period: u32) -> Result<UnloadQuota, ReadFailed>;
}

/// Keeps the last quota that the chain showed.
///
/// It reads the chain only when somebody asks and it has no quota of the current
/// period, or when [`read_again`](Self::read_again) asks for a new one. Each build of
/// an unload reads the tokens anyway and passes the result on with
/// [`record_build`](Self::record_build).
///
/// It answers none while the quota is not known, because no read of the period has
/// succeeded yet. That does not mean that no token is free. A caller that must not wait
/// for the chain asks [`known_quota`](Self::known_quota).
pub struct UnloadQuotaTracker {
	source: Arc<dyn UnloadQuotaSource>,
	read_time_limit: Duration,
	kept: Mutex<Option<UnloadQuota>>,
	/// Held during a read, and while the answer of a build replaces the kept one. So an
	/// older answer never replaces the one of a build.
	reading: AsyncMutex<()>,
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
			reading: AsyncMutex::new(()),
			ended_reads: AtomicU64::new(0),
		}
	}

	/// The kept quota, if it is of the period that contains `now`, in Unix seconds. Never
	/// reads the chain, and does not wait for a read that runs.
	pub fn known_quota(&self, now: u64, params: &ChainParams) -> Option<UnloadQuota> {
		self.kept_quota_of(token_period_number(now, params))
	}

	fn kept_quota_of(&self, period: u32) -> Option<UnloadQuota> {
		self.kept.lock().clone().filter(|quota| quota.period == period)
	}

	/// The quota of the period that contains `now`, in Unix seconds. Reads the chain when
	/// none is kept. After a failed read the next question reads again.
	pub async fn current_quota(&self, now: u64, params: &ChainParams) -> Option<UnloadQuota> {
		let period = token_period_number(now, params);
		let ended_reads = self.ended_reads.load(Ordering::Relaxed);
		let _reading = self.reading.lock().await;
		if self.kept_quota_of(period).is_none() {
			self.read_unless_shared(period, ended_reads).await;
		}
		self.kept_quota_of(period)
	}

	/// The same, but reads the chain also when a quota is kept. When the read fails, the
	/// kept one is still the answer.
	///
	/// The kept one can show too few tokens, for example after the user became a member
	/// of People. So this has to be called before an operation is refused, or waits for
	/// the next period, because of too few tokens.
	pub async fn read_again(&self, now: u64, params: &ChainParams) -> Option<UnloadQuota> {
		let period = token_period_number(now, params);
		let ended_reads = self.ended_reads.load(Ordering::Relaxed);
		let _reading = self.reading.lock().await;
		self.read_unless_shared(period, ended_reads).await;
		self.kept_quota_of(period)
	}

	/// Reads the quota of `period` and keeps it, unless the question shares the read of
	/// another one. The caller holds `reading`.
	///
	/// For example, five payments start at once without a connection. The first question
	/// reads, and the other four wait for the lock. When the read has failed after ten
	/// seconds, they take that result and do not each read for ten seconds more.
	///
	/// `ended_reads_when_asked` is how many reads had ended when the question came. A
	/// higher number now means that it waited for a read.
	async fn read_unless_shared(&self, period: u32, ended_reads_when_asked: u64) {
		let has_waited_for_read =
			self.ended_reads.load(Ordering::Relaxed) != ended_reads_when_asked;
		let is_of_period = |quota: &UnloadQuota| quota.period == period;
		if has_waited_for_read && self.kept.lock().as_ref().is_none_or(is_of_period) {
			return;
		}
		let read = self.read_within_time_limit(period).await;
		let mut kept = self.kept.lock();
		match read {
			Ok(quota) => *kept = Some(quota),
			// The last answer is still the best one, unless it is about another period.
			Err(ReadFailed) => *kept = kept.take().filter(is_of_period),
		}
		self.ended_reads.fetch_add(1, Ordering::Relaxed);
	}

	async fn read_within_time_limit(&self, period: u32) -> Result<UnloadQuota, ReadFailed> {
		let read = within(self.read_time_limit, self.source.read_quota(period)).await;
		read.unwrap_or_else(|| {
			tracing::warn!(period, "the read of the unload quota took too long");
			Err(ReadFailed)
		})
	}

	/// Replaces the kept quota with `quota`, which a build of unloads just read, and
	/// counts the tokens it `picked` from it as used. Ignores a quota of an earlier
	/// period than the kept one.
	///
	/// A record forgets the token of an attempt that ended, although the chain may
	/// have used it. So a picked token stays used here until the next read.
	pub async fn record_build(&self, mut quota: UnloadQuota, picked: &[TokenId]) {
		if let Some(tokens) = &mut quota.member_tokens {
			tokens.used_slots.extend(picked.iter().map(|token| token.slot));
		}
		let _reading = self.reading.lock().await;
		let mut kept = self.kept.lock();
		if kept.as_ref().is_none_or(|kept| kept.period <= quota.period) {
			*kept = Some(quota);
		}
	}
}

#[cfg(test)]
mod tests;
