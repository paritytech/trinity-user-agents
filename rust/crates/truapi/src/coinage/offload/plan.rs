//! [`plan`]: the next phase of an offload.

use core::cmp::Reverse;

use super::{Offload, holdings::Holdings, offboarded};
use crate::coinage::{
	Asset, ChainParams, Snapshot,
	ledger::{AssetRecord, total_value},
	operation::{OpKey, OperationEnd, StepWait},
	registration::RecordFacts,
	selection::{Forms, SelectError, SelectRequest, Selection, Want, select},
	tokens::{count_tokens_for_new_operation, next_period_start},
	unload_groups::{UnloadTarget, divide_into_unloads},
};

/// The next phase of an offload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
	/// Unload these entries into the destination.
	Offboard(Selection),
	/// Recycle these coins into entries of the purse.
	Recycle(Vec<Asset>),
	/// Nothing can be done yet. The next block can change that, also before the time of
	/// the wait.
	Wait(StepWait),
	/// An unload has no final result yet. The value that it delivers counts only then, and
	/// a plan before that would pay it a second time.
	AwaitResult,
	/// The amount is offboarded.
	Done,
	/// Nothing in the purse covers the rest, or a transaction of the offload failed
	/// for good (invariant 4).
	Failed,
	/// The offload was cancelled, and none of its transactions is open.
	Cancelled,
}

impl From<OperationEnd> for Phase {
	fn from(end: OperationEnd) -> Self {
		match end {
			OperationEnd::Done => Self::Done,
			OperationEnd::Failed => Self::Failed,
			OperationEnd::Cancelled => Self::Cancelled,
		}
	}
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
	if view.registrations().operation_records(key).any(is_open_unload) {
		Phase::AwaitResult
	} else if remaining == 0 {
		Phase::Done
	} else if view.operation(key).is_some_and(|operation| operation.cancel_requested) {
		planned.end_cancelled()
	} else if view.registrations().operation_records(key).any(RecordFacts::has_failed) {
		Phase::Failed
	} else {
		planned.cover(remaining)
	}
}

/// Whether `facts` is an unload without a final result. A record whose call cannot
/// be read counts as one.
fn is_open_unload(facts: &RecordFacts) -> bool {
	let may_unload = facts.params().is_none_or(|params| params.call.is_unload());
	may_unload && !facts.has_failed() && !facts.has_finally_succeeded()
}

impl PlannedOffload<'_> {
	/// Whether the free tokens are enough for the unloads of the whole amount.
	///
	/// Entries that are not ready, and those that its coins become, are counted as if
	/// all of one denomination that no block shows in a ring yet land in one ring. The
	/// offload may need more tokens later, and then waits for the next token period.
	pub fn has_enough_tokens(&self) -> bool {
		let (amount, holdings) = (self.offload.amount, self.holdings());
		if holdings.usable_entries >= amount {
			return self.select_entries(amount) != Err(SelectError::NoUnloadToken);
		}
		let mut spent = pick_largest(&holdings.counted_entries, amount);
		let deficit = amount.saturating_sub(total_value(&spent));
		spent.extend(pick_largest(&holdings.recyclable_coins, deficit));
		let target = UnloadTarget::ExternalAsset;
		let unloads = divide_into_unloads(&spent, amount, target, self.view, self.params);
		let free_tokens = count_tokens_for_new_operation(self.now, self.view, self.params);
		unloads.len() <= free_tokens as usize
	}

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
		match self.select_entries(remaining) {
			Ok(selection) => Phase::Offboard(selection),
			Err(SelectError::NoUnloadToken) => Phase::Wait(self.wait_for_token()),
			Err(SelectError::InsufficientFunds { .. }) => Phase::Failed,
		}
	}

	/// The usable entries that cover `amount` cents.
	fn select_entries(&self, amount: u64) -> Result<Selection, SelectError> {
		let request = SelectRequest {
			purse: self.offload.from,
			want: Want::Amount(amount),
			forms: Forms::EntriesOnly,
			initiator: Some(self.offload.initiator),
			held_back: self.takes_held_back(),
		};
		select(self.view, request, self.now, self.params)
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
		let coins = pick_largest(&holdings.recyclable_coins, deficit);
		return Phase::Recycle(coins.into_iter().map(|coin| coin.asset).collect());
	}
	if recyclable + holdings.arriving_coins >= deficit {
		return Phase::Wait(StepWait::NextRun);
	}
	Phase::Failed
}

/// The largest of `assets` that together are worth at least `value` cents, or all of
/// them.
fn pick_largest(assets: &[AssetRecord], value: u64) -> Vec<AssetRecord> {
	let mut assets = assets.to_vec();
	assets.sort_by_key(|record| (Reverse(record.exponent), record.asset));
	let mut picked = Vec::new();
	let mut picked_value = 0;
	for record in assets {
		if picked_value >= value {
			break;
		}
		picked_value += record.exponent.value();
		picked.push(record);
	}
	picked
}
