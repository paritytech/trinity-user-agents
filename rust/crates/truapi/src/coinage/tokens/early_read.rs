//! [`keep_quota_known`]: reads the unload quota before somebody needs it.

use core::time::Duration;

use super::{UnloadQuota, UnloadQuotaTracker, next_period_start};
use crate::{coinage::ChainParams, time::Timer};

/// The longest pause between two looks at the quota. It is the pause after a failed read too.
const LONGEST_PAUSE: Duration = Duration::from_mins(1);

/// The time between two checks whether a personhood ring holds the user by now. A new user
/// joins a ring some minutes after the first start, and the policy recycles nothing before.
const MEMBERSHIP_CHECK_INTERVAL: Duration = Duration::from_hours(1);

/// Reads the quota in the background, once now and once at the beginning of each token
/// period. After a failed read it tries again within a minute. While no personhood ring holds
/// the user, it checks that again every hour, and a check that fails is also repeated only after
/// an hour. Never returns, so whoever runs it stops it by dropping it.
///
/// A payment that starts while nobody knows how many tokens are free is accepted. Without
/// this read, that would be so for the first payment of every day. If no token is free then,
/// its payee waits for coins that never come.
///
/// `now` gives the time in Unix seconds. `params` gives the current parameters, or none while
/// the layer has not started.
pub async fn keep_quota_known(
	tracker: &UnloadQuotaTracker,
	timer: &dyn Timer,
	now: impl Fn() -> u64,
	params: impl Fn() -> Option<ChainParams>,
) {
	let mut last_membership_check = None;
	loop {
		let pause = match params() {
			Some(params) => {
				// This reads the chain only while no quota of the period is known.
				let quota = tracker.current_quota(now(), &params).await;
				last_membership_check =
					check_membership(tracker, quota, last_membership_check, now()).await;
				let until_next_period = next_period_start(now(), &params).saturating_sub(now());
				LONGEST_PAUSE.min(Duration::from_secs(until_next_period))
			},
			None => LONGEST_PAUSE,
		};
		timer.sleep(pause).await;
	}
}

/// Reads the quota again when `quota` says that no ring holds the user and the last check of that
/// was an hour ago. A read that fails is a check too. Returns the time of the last check, or
/// none when `quota` does not say so.
async fn check_membership(
	tracker: &UnloadQuotaTracker,
	quota: Option<UnloadQuota>,
	last_check: Option<u64>,
	now: u64,
) -> Option<u64> {
	let without_ring = quota.filter(UnloadQuota::is_without_membership)?;
	// The read that gave `quota` was the first check.
	let last_check = last_check.unwrap_or(now);
	if now < last_check + MEMBERSHIP_CHECK_INTERVAL.as_secs() {
		return Some(last_check);
	}
	tracker.read_again(&without_ring).await;
	Some(now)
}

#[cfg(test)]
mod tests;
