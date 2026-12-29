//! [`keep_quota_known`]: reads the unload quota before somebody needs it.

use core::time::Duration;

use super::{UnloadQuotaTracker, next_period_start};
use crate::{coinage::ChainParams, time::Timer};

/// The longest pause between two looks at the quota. It is the pause after a failed read too.
const LONGEST_PAUSE: Duration = Duration::from_mins(1);

/// Reads the quota in the background, once now and once at the beginning of each token
/// period. After a failed read it tries again within a minute. Never returns, so whoever
/// runs it stops it by dropping it.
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
	loop {
		let pause = match params() {
			Some(params) => {
				// This reads the chain only while no quota of the period is known.
				tracker.current_quota(now(), &params).await;
				let until_next_period = next_period_start(now(), &params).saturating_sub(now());
				LONGEST_PAUSE.min(Duration::from_secs(until_next_period))
			},
			None => LONGEST_PAUSE,
		};
		timer.sleep(pause).await;
	}
}

#[cfg(test)]
mod tests;
