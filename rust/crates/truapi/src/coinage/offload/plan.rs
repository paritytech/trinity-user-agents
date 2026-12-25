//! [`plan`]: the next phase of an offload.

use core::cmp::Reverse;

use super::{Offload, holdings::Holdings, offboarded};
use crate::coinage::{
	Asset, ChainParams, Snapshot,
	ledger::{AssetRecord, total_value},
	operation::{OpKey, StepWait},
	registration::RecordFacts,
	selection::{Forms, SelectError, SelectRequest, Selection, Want, select},
	tokens::next_period_start,
};

/// The next phase of an offload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
	/// Unload these entries into the destination.
	Offboard(Selection),
	/// Recycle these coins into entries of the purse.
	Recycle(Vec<Asset>),
	/// Nothing can be done yet.
	Wait(StepWait),
	/// The amount is offboarded.
	Done,
	/// Nothing in the purse covers the rest, or a transaction of the offload failed
	/// for good (invariant 4).
	Failed,
	/// The offload was cancelled, and none of its transactions is open.
	Cancelled,
}

/// An offload and the state it is planned in.
pub struct PlannedOffload<'a> {
	/// The ledger.
	pub view: &'a Snapshot,
	/// The key of the offload's operation.
	pub key: &'a OpKey,
	/// What it was asked to do.
	pub offload: &'a Offload,
	/// The current time, in Unix seconds.
	pub now: u64,
	/// The parameters of the chain.
	pub params: &'a ChainParams,
}

/// The next phase, a pure function of the snapshot and `now`.
///
/// The order is that of both shipped wallets: the entries that are ready, then all
/// entries, then coins, the largest first. A transaction that failed ends the
/// offload, because its policy has already retried it until its deadline.
pub fn plan(
	view: &Snapshot,
	key: &OpKey,
	offload: &Offload,
	now: u64,
	params: &ChainParams,
) -> Phase {
	let remaining = offload.amount.saturating_sub(offboarded(view, key));
	let planned = PlannedOffload { view, key, offload, now, params };
	if remaining == 0 {
		Phase::Done
	} else if view.operation(key).is_some_and(|operation| operation.cancel_requested) {
		planned.end_cancelled()
	} else if view.registrations().operation_records(key).any(RecordFacts::has_failed) {
		Phase::Failed
	} else {
		planned.cover(remaining)
	}
}

impl PlannedOffload<'_> {
	/// The end of a cancelled offload, once none of its transactions is open.
	fn end_cancelled(&self) -> Phase {
		let mut records = self.view.registrations().operation_records(self.key);
		if records.any(|facts| !facts.has_failed() && !facts.has_finally_succeeded()) {
			return Phase::Wait(StepWait::NextRun);
		}
		Phase::Cancelled
	}

	/// The phase that brings the offload closer to the `remaining` cents.
	fn cover(&self, remaining: u64) -> Phase {
		let holdings = self.holdings();
		if holdings.usable_entries >= remaining {
			return self.offboard(remaining);
		}
		match remaining.saturating_sub(holdings.entries()) {
			0 => wait_for_entries(&holdings),
			deficit => recycle(&holdings, deficit),
		}
	}

	/// The unload of `remaining` cents, for which the usable entries are enough.
	fn offboard(&self, remaining: u64) -> Phase {
		let request = SelectRequest {
			purse: self.offload.from,
			want: Want::Amount(remaining),
			forms: Forms::EntriesOnly,
			initiator: Some(self.offload.initiator),
			held_back: self.takes_held_back(),
		};
		match select(self.view, request, self.now, self.params) {
			Ok(selection) => Phase::Offboard(selection),
			Err(SelectError::NoUnloadToken) => Phase::Wait(self.wait_for_token()),
			Err(SelectError::InsufficientFunds { .. }) => Phase::Failed,
		}
	}

	/// The wait for a free unload token, which comes with the next token period. A
	/// recycle phase reserves no token, so its value can arrive after the tokens of
	/// the day are used up. Before the first read of the allowance nothing is known
	/// about the tokens, and the next block may show it.
	fn wait_for_token(&self) -> StepWait {
		match self.view.unload_allowance() {
			Some(_) => StepWait::Until(next_period_start(self.now, self.params)),
			None => StepWait::NextRun,
		}
	}
}

/// The wait for entries that cover the amount once they are usable. Each block can
/// show an arriving one, so only ripening entries alone give a time.
fn wait_for_entries(holdings: &Holdings) -> Phase {
	let ripe_at = holdings.first_ripe_at.filter(|_| holdings.arriving_entries == 0);
	Phase::Wait(ripe_at.map_or(StepWait::NextRun, StepWait::Until))
}

/// The recycling that makes up a `deficit` of cents, or the wait for coins that
/// would.
fn recycle(holdings: &Holdings, deficit: u64) -> Phase {
	let recyclable = total_value(&holdings.recyclable_coins);
	if recyclable >= deficit {
		return Phase::Recycle(pick_largest_coins(&holdings.recyclable_coins, deficit));
	}
	if recyclable + holdings.arriving_coins >= deficit {
		return Phase::Wait(StepWait::NextRun);
	}
	Phase::Failed
}

/// The largest of `coins` that together are worth at least `deficit` cents.
fn pick_largest_coins(coins: &[AssetRecord], deficit: u64) -> Vec<Asset> {
	let mut coins = coins.to_vec();
	coins.sort_by_key(|coin| (Reverse(coin.exponent), coin.asset));
	let mut picked = Vec::new();
	let mut value = 0;
	for coin in coins {
		if value >= deficit {
			break;
		}
		value += coin.exponent.value();
		picked.push(coin.asset);
	}
	picked
}
