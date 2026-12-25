//! F3 · Top-ups: loading what an external account holds into entries, one step at
//! a time.
//!
//! A step waits for the whole amount. When the account is still short after the
//! waiting time of both shipped wallets, the step loads the entries that the
//! account covers, the largest first. More money can arrive until the deadline of
//! the top-up, and another step loads it. Each load retries by its own policy, and
//! no step registers again what a load has given up.

mod progress;
mod step;

pub use progress::{advance, begin, resume_due};
pub use step::{FUNDS_WAIT, TopUpStep, plan_step};

use parity_scale_codec::{Decode, Encode};

use super::{PurseId, Snapshot, ledger::total_value, operation::OpKey, registration::RecordFacts};

/// What one top-up was asked to do, stored as its operation's arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct TopUp {
	/// The account of the external asset that pays.
	pub from: [u8; 32],
	/// How many cents.
	pub amount: u64,
	/// The purse that receives the entries.
	pub into: PurseId,
}

/// What the loads of a top-up have done so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TopUpLoads {
	/// The value of every registered load, in cents.
	pub registered: u64,
	/// The value of the loads that succeeded for good, in cents.
	pub loaded: u64,
	/// Whether a load has no final result yet.
	pub is_one_open: bool,
}

impl TopUpLoads {
	/// The loads of the top-up `key`.
	pub fn read(view: &Snapshot, key: &OpKey) -> Self {
		let mut loads = Self::default();
		for facts in view.registrations().operation_records(key) {
			let value = loaded_value(facts, view);
			loads.registered += value;
			if facts.has_finally_succeeded() {
				loads.loaded += value;
			} else if !facts.has_failed() {
				loads.is_one_open = true;
			}
		}
		loads
	}
}

/// The value of the entries that the load `facts` creates.
fn loaded_value(facts: &RecordFacts, view: &Snapshot) -> u64 {
	total_value(facts.assets.outputs.iter().filter_map(|entry| view.asset(entry)))
}

#[cfg(test)]
mod tests;
