//! [`UnloadQuotaTracker`]: the quota that the chain last showed, kept in memory.

use core::time::Duration;
use std::sync::Arc;

use futures::lock::Mutex as AsyncMutex;
use parking_lot::Mutex;

use super::{TokenId, UnloadQuota, token_period_number};
use crate::{
	coinage::{ChainParams, ledger::ReadFailed},
	time::within,
};

/// How long a read may take. Everybody who asks for the quota waits for it, and so do the
/// builds of a round.
const READ_TIME_LIMIT: Duration = Duration::from_secs(10);

/// Reads the user's unload quota from the chain.
#[async_trait::async_trait]
pub trait UnloadQuotaSource: Send + Sync {
	/// The quota of `period` at the best block. That no personhood ring holds the user is
	/// an answer too, see [`UnloadQuota::without_membership`]. The source logs why a read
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
/// Only one caller reads at a time, and the others wait. A caller who waited takes the
/// quota that was read meanwhile. When that read failed, the caller reads again.
///
/// It answers none while the quota is not known, because no read of the period has
/// succeeded yet. That does not mean that no token is free.
pub struct UnloadQuotaTracker {
	source: Arc<dyn UnloadQuotaSource>,
	read_time_limit: Duration,
	kept: Mutex<Option<UnloadQuota>>,
	/// Held during a read, and while the quota of a build replaces the kept one. So an older
	/// answer never replaces the one of a build.
	reading: AsyncMutex<()>,
}

impl UnloadQuotaTracker {
	/// A tracker that has no quota yet and reads it from `source`.
	pub fn new(source: Arc<dyn UnloadQuotaSource>) -> Self {
		Self {
			source,
			read_time_limit: READ_TIME_LIMIT,
			kept: Mutex::new(None),
			reading: AsyncMutex::new(()),
		}
	}

	/// The kept quota, if it is of the period that contains `now`, in Unix seconds. Never
	/// reads the chain, and does not wait for a read that runs.
	pub fn known_quota(&self, now: u64, params: &ChainParams) -> Option<UnloadQuota> {
		let period = token_period_number(now, params);
		self.kept.lock().clone().filter(|quota| quota.period == period)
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
		let read_meanwhile = self.kept.lock().clone().filter(is_newer);
		match read_meanwhile {
			Some(newer) => newer,
			None => {
				let read = self.read_and_keep(outdated.period).await;
				read.unwrap_or_else(|| outdated.clone())
			},
		}
	}

	/// Reads the quota of `period` and keeps it. None when the read failed. The caller holds
	/// `reading`.
	async fn read_and_keep(&self, period: u32) -> Option<UnloadQuota> {
		let quota = self.read_within_time_limit(period).await.ok()?;
		*self.kept.lock() = Some(quota.clone());
		Some(quota)
	}

	async fn read_within_time_limit(&self, period: u32) -> Result<UnloadQuota, ReadFailed> {
		let read = within(self.read_time_limit, self.source.read_quota(period)).await;
		read.unwrap_or_else(|| {
			tracing::warn!(period, "the read of the unload quota took too long");
			Err(ReadFailed)
		})
	}

	/// The quota that the chain shows now, for a build that picks tokens from it. The build
	/// passes it on with [`record_build`](Self::record_build) once it has picked.
	pub async fn read_for_build(
		&self,
		now: u64,
		params: &ChainParams,
	) -> Result<UnloadQuota, ReadFailed> {
		self.read_within_time_limit(token_period_number(now, params)).await
	}

	/// Replaces the kept quota with `quota`, which a build of unloads just read, and
	/// counts the tokens it `picked` from it as used. Ignores a quota of an earlier
	/// period than the kept one.
	///
	/// A record forgets the token of an attempt that ended, although the chain may
	/// have used it. So a picked token stays used here until the next read.
	pub async fn record_build(&self, mut quota: UnloadQuota, picked: &[TokenId]) {
		quota.mark_used(picked);
		let _reading = self.reading.lock().await;
		let mut kept = self.kept.lock();
		if kept.as_ref().is_none_or(|kept| kept.period <= quota.period) {
			*kept = Some(quota);
		}
	}
}

#[cfg(test)]
mod tests;
