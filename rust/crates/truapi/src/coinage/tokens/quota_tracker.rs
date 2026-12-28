//! [`UnloadQuotaTracker`]: the quota that the chain last showed, kept in memory.

use std::sync::Arc;

use futures::lock::Mutex;

use super::{TokenId, UnloadQuota, token_period_number};
use crate::coinage::ChainParams;

/// Reads the user's unload quota from the chain.
#[async_trait::async_trait]
pub trait UnloadQuotaSource: Send + Sync {
	/// The quota of `period`, read at the best block. None when no personhood ring
	/// holds the user or a read failed. The source logs the reason.
	async fn read_quota(&self, period: u32) -> Option<UnloadQuota>;
}

/// Keeps the last quota that the chain showed.
///
/// It reads the chain only when somebody asks and it has no quota of the current
/// period. No other refresh is needed, because each build of an unload reads the
/// tokens anyway and passes the result on with [`record_build`](Self::record_build).
pub struct UnloadQuotaTracker {
	source: Arc<dyn UnloadQuotaSource>,
	/// The lock is held during a read, so that questions asked meanwhile share its
	/// answer, and an older answer never replaces the one of a build.
	last: Mutex<Option<UnloadQuota>>,
}

impl UnloadQuotaTracker {
	/// A tracker that has no quota yet and reads it from `source`.
	pub fn new(source: Arc<dyn UnloadQuotaSource>) -> Self {
		Self { source, last: Mutex::new(None) }
	}

	/// The quota of the period that contains `now`, in Unix seconds. None when it is
	/// not known and cannot be read. The next question then reads again.
	pub async fn current_quota(&self, now: u64, params: &ChainParams) -> Option<UnloadQuota> {
		let period = token_period_number(now, params);
		let mut last = self.last.lock().await;
		if last.as_ref().is_none_or(|quota| quota.period != period) {
			*last = self.source.read_quota(period).await;
		}
		last.clone()
	}

	/// Replaces the kept quota with `quota`, which a build of unloads just read, and
	/// counts the tokens it `picked` from it as used.
	///
	/// A record forgets the token of an attempt that ended, although the chain may
	/// have used it. So a picked token stays used here until the next read.
	pub async fn record_build(&self, mut quota: UnloadQuota, picked: &[TokenId]) {
		quota.used.extend(picked.iter().map(|token| token.slot));
		*self.last.lock().await = Some(quota);
	}
}

#[cfg(test)]
mod tests;
