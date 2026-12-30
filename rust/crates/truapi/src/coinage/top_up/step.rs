//! [`TopUpStep`]: what a top-up does next.

use core::time::Duration;

use crate::coinage::{ChainParams, denominations::denominations, operation::OperationEnd};

/// How long a step waits for the whole amount before it loads what the account covers, as in
/// both apps. A transfer that is still on its way is the usual reason for a short account.
const FUNDS_WAIT: Duration = Duration::from_secs(30);

/// The next step of a top-up that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopUpStep {
	/// Load this many cents now.
	Load(u64),
	/// Wait for the whole amount until this time, in Unix seconds.
	WaitForFunds(u64),
	/// A load has no final result yet. Only that shows whether another one is needed.
	AwaitResult,
	/// The account that pays could not be read. The next run tries again.
	AccountUnreadable,
	/// Nothing more. The top-up has ended like this.
	End(OperationEnd),
}

/// What a top-up still needs, and what is there for it. Both are in cents.
#[derive(Clone, Copy)]
pub struct Funding {
	/// What it still has to load.
	pub missing: u64,
	/// What the account holds.
	pub available: u64,
}

/// The next step of a top-up with this `funding`. `waiting_until` is the end of the wait that
/// an earlier step stored.
pub fn plan_load(
	funding: Funding,
	waiting_until: Option<u64>,
	now: u64,
	params: &ChainParams,
) -> TopUpStep {
	if funding.available >= funding.missing {
		return TopUpStep::Load(funding.missing);
	}
	let covered = covered_value(funding, params);
	match waiting_until {
		Some(until) if until > now => TopUpStep::WaitForFunds(until),
		Some(_) if covered > 0 => TopUpStep::Load(covered),
		Some(_) | None => TopUpStep::WaitForFunds(now + FUNDS_WAIT.as_secs()),
	}
}

/// The value of the missing entries that the account pays for, the largest first. An entry that
/// does not fit is left out, and a smaller one may still fit.
fn covered_value(funding: Funding, params: &ChainParams) -> u64 {
	let mut left = funding.available;
	for exponent in denominations(funding.missing, params) {
		if exponent.value() <= left {
			left -= exponent.value();
		}
	}
	funding.available - left
}
