//! Top-ups: loading what an account of the external asset holds into recycler entries.
//!
//! A top-up goes on step by step until its deadline:
//!
//! 1. While the account holds the whole amount, it is loaded at once.
//! 2. When the account is short, the step waits half a minute for a transfer that is still on its
//!    way. Then it loads the entries that the account covers, the largest first.
//! 3. Once these loads have a final result, the next step does the same for the rest.
//!
//! [`begin`] records a top-up, its caller runs the first step with [`advance`], and
//! [`resume_due`] runs the later ones at each block. Each load retries by its own policy. A
//! load that was given up is not registered again.

mod progress;
mod step;

pub use progress::{advance, begin, resume_due};

use parity_scale_codec::{Decode, Encode};
use subxt::utils::AccountId32;

use super::{PurseId, Snapshot, ledger::total_value, operation::OpKey, registration::RecordFacts};

/// What one top-up was asked to do, stored as its operation's arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct TopUp {
	/// The account of the external asset that pays.
	pub from: AccountId32,
	/// How many cents.
	pub amount: u64,
	/// The purse that receives the entries.
	pub into: PurseId,
}

/// What the loads of a top-up have done so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TopUpLoads {
	/// The value of every registered load, in cents.
	registered: u64,
	/// The value of the loads that succeeded for good, in cents.
	loaded: u64,
	/// Whether a load has no final result yet.
	is_one_open: bool,
}

impl TopUpLoads {
	/// The loads of the top-up `key`.
	fn from_records(view: &Snapshot, key: &OpKey) -> Self {
		let mut loads = Self::default();
		for facts in view.registrations().operation_records(key) {
			let value = loaded_value(facts, view);
			loads.registered += value;
			if facts.has_finally_succeeded() {
				loads.loaded += value;
			}
			loads.is_one_open |= facts.is_open();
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
