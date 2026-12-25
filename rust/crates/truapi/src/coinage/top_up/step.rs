//! [`plan_step`]: what a top-up does next.

use core::time::Duration;

use super::TopUpLoads;
use crate::coinage::{ChainParams, denominations::denominations};

/// How long a step waits for the whole amount before it loads what the account
/// covers, as in both shipped wallets. A transfer that is still on its way is the
/// usual reason for a short account.
pub const FUNDS_WAIT: Duration = Duration::from_secs(30);

/// The next step of a top-up that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopUpStep {
	/// Load this many cents now.
	Load(u64),
	/// Wait for the whole amount until this time, in Unix seconds.
	WaitForFunds(u64),
	/// Go on with the wait that is stored.
	KeepWaiting,
}

/// The next step of a top-up of `amount` cents whose account holds `funds` cents.
/// `waiting_until` is the end of the wait that an earlier step stored. None of
/// `loads` may be open.
pub fn plan_step(
	amount: u64,
	loads: TopUpLoads,
	funds: u64,
	waiting_until: Option<u64>,
	now: u64,
	params: &ChainParams,
) -> TopUpStep {
	let missing = amount.saturating_sub(loads.registered);
	if funds >= missing {
		return TopUpStep::Load(missing);
	}
	let covered = covered_value(missing, funds, params);
	let next_wait = TopUpStep::WaitForFunds(now + FUNDS_WAIT.as_secs());
	match waiting_until {
		None => next_wait,
		Some(until) if until > now => TopUpStep::KeepWaiting,
		Some(_) if covered == 0 => next_wait,
		Some(_) => TopUpStep::Load(covered),
	}
}

/// The value of the entries of `missing` cents that `funds` cents pay for, the
/// largest first. An entry that does not fit is left out, and a smaller one may
/// still fit.
fn covered_value(missing: u64, funds: u64, params: &ChainParams) -> u64 {
	let mut left = funds;
	for exponent in denominations(missing, params) {
		if exponent.value() <= left {
			left -= exponent.value();
		}
	}
	funds - left
}
