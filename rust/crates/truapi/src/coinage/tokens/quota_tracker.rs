//! [`UnloadQuotaTracker`]: the quota that the chain last showed, kept in memory.

use core::time::Duration;
use std::sync::Arc;

use futures::lock::Mutex as AsyncMutex;
use parking_lot::Mutex;

use super::{TokenId, UnloadQuota, token_period_number};
use crate::{
	chain::HashAndNumber,
	coinage::{ChainParams, ledger::ReadFailed},
	time::within,
};

/// How long the start of an operation waits for the quota. Without an answer it still knows
/// the last quota, or accepts the operation while none is known.
const START_TIME_LIMIT: Duration = Duration::from_secs(10);

/// How long a round of builds waits for its tokens. An unload cannot be built without the
/// answer, so a slow connection has to be able to give it. The other transactions of the
/// round wait that long too.
const BUILD_TIME_LIMIT: Duration = Duration::from_secs(30);

/// Reads the user's unload quota from the chain.
#[async_trait::async_trait]
pub trait UnloadQuotaSource: Send + Sync {
	/// The quota of `period` at `block`, or at the best block of this moment if none is
	/// given. That no personhood ring holds the user is an answer too, see
	/// [`UnloadQuota::without_membership`]. The source logs why a read failed.
	async fn read_quota(
		&self,
		period: u32,
		block: Option<HashAndNumber>,
	) -> Result<UnloadQuota, ReadFailed>;
}

/// Keeps the last quota that the chain showed.
///
/// It reads the chain only when somebody asks and it has no quota of the current
/// period, or when [`read_again`](Self::read_again) asks for a new one. Each round of
/// builds reads the tokens anyway and passes the result on with
/// [`record_build`](Self::record_build).
///
/// Only one question reads at a time, and the others wait. A caller who waited takes the
/// quota that was read meanwhile. When that read failed, the caller reads again. A round of
/// builds waits for no question.
///
/// It answers none while the quota is not known, because no read of the period has
/// succeeded yet. That does not mean that no token is free.
pub struct UnloadQuotaTracker {
	source: Arc<dyn UnloadQuotaSource>,
	start_time_limit: Duration,
	build_time_limit: Duration,
	kept: Mutex<KeptQuota>,
	/// Held while a question reads the chain.
	reading: AsyncMutex<()>,
}

/// The last quota, if there is one, and how many builds have replaced it.
#[derive(Default)]
struct KeptQuota {
	quota: Option<UnloadQuota>,
	recorded_builds: u64,
}

impl UnloadQuotaTracker {
	/// A tracker that has no quota yet and reads it from `source`.
	pub fn new(source: Arc<dyn UnloadQuotaSource>) -> Self {
		Self {
			source,
			start_time_limit: START_TIME_LIMIT,
			build_time_limit: BUILD_TIME_LIMIT,
			kept: Mutex::default(),
			reading: AsyncMutex::new(()),
		}
	}

	/// The same tracker, whose rounds of builds wait `limit` for their tokens.
	pub fn with_build_time_limit(self, limit: Duration) -> Self {
		Self { build_time_limit: limit, ..self }
	}

	/// The kept quota, if it is of the period that contains `now`, in Unix seconds. Never
	/// reads the chain, and does not wait for a read that runs.
	pub fn known_quota(&self, now: u64, params: &ChainParams) -> Option<UnloadQuota> {
		let period = token_period_number(now, params);
		self.kept.lock().quota.clone().filter(|quota| quota.period == period)
	}

	/// The quota of the period that contains `now`, in Unix seconds. Reads the chain when
	/// none is kept. After a failed read the next question reads again.
	pub async fn current_quota(&self, now: u64, params: &ChainParams) -> Option<UnloadQuota> {
		let _reading = self.reading.lock().await;
		match self.known_quota(now, params) {
			Some(known) => Some(known),
			None => self.read_and_keep(token_period_number(now, params)).await,
		}
	}

	/// A newer quota than `outdated`, which the caller got from here and which has too few
	/// tokens. When the read fails, `outdated` is still the answer.
	///
	/// A kept quota can show too few tokens, for example after the user became a member of
	/// People. So this has to be called before an operation is refused, or waits for the
	/// next period, because of too few tokens.
	pub async fn read_again(&self, outdated: &UnloadQuota) -> UnloadQuota {
		let _reading = self.reading.lock().await;
		let is_newer = |kept: &UnloadQuota| kept != outdated && kept.period >= outdated.period;
		let read_meanwhile = self.kept.lock().quota.clone().filter(is_newer);
		match read_meanwhile {
			Some(newer) => newer,
			None => {
				let read = self.read_and_keep(outdated.period).await;
				read.unwrap_or_else(|| outdated.clone())
			},
		}
	}

	/// Reads the quota of `period` and returns what is kept then. None when the read failed.
	/// The caller holds `reading`.
	///
	/// A build can record its quota during the read. That one stays, because it counts the
	/// tokens that the build picked as used, and the read may not show them yet.
	async fn read_and_keep(&self, period: u32) -> Option<UnloadQuota> {
		let builds_before = self.kept.lock().recorded_builds;
		let read = within(self.start_time_limit, self.source.read_quota(period, None)).await;
		let quota = read.unwrap_or_else(|| {
			tracing::warn!(period, "the read of the unload quota took too long");
			Err(ReadFailed)
		});
		let quota = quota.ok()?;

		let mut kept = self.kept.lock();
		let has_newer_build = kept.recorded_builds != builds_before &&
			kept.quota.as_ref().is_some_and(|recorded| recorded.period >= period);
		if !has_newer_build {
			kept.quota = Some(quota);
		}
		kept.quota.clone()
	}

	/// How long a round of builds may wait for everything that it reads about its tokens.
	pub fn build_time_limit(&self) -> Duration {
		self.build_time_limit
	}

	/// The quota that `block` shows, for a build that picks tokens from it. `block` is the one
	/// that the build reads everything else at. The build passes the quota on with
	/// [`record_build`](Self::record_build) once it has picked.
	pub async fn read_for_build(
		&self,
		block: HashAndNumber,
		now: u64,
		params: &ChainParams,
	) -> Result<UnloadQuota, ReadFailed> {
		self.source.read_quota(token_period_number(now, params), Some(block)).await
	}

	/// Replaces the kept quota with `quota`, which a build of unloads just read, and
	/// counts the tokens it `picked` from it as used. Ignores a quota of an earlier
	/// period than the kept one.
	///
	/// A record forgets the token of an attempt that ended, although the chain may
	/// have used it. So a picked token stays used here until the next read.
	pub fn record_build(&self, mut quota: UnloadQuota, picked: &[TokenId]) {
		quota.mark_used(picked);
		let mut kept = self.kept.lock();
		if kept.quota.as_ref().is_none_or(|kept| kept.period <= quota.period) {
			kept.quota = Some(quota);
			kept.recorded_builds += 1;
		}
	}
}

#[cfg(test)]
mod tests;
