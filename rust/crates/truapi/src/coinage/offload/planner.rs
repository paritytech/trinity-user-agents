//! [`OffloadPlanner`]: decides the next phase of an offload.

use core::cmp::Reverse;

use super::{Offload, holdings::Holdings, paid_out_value};
use crate::coinage::{
	Asset,
	classification::WalletFacts,
	ledger::{AssetRecord, total_value},
	operation::{OpKey, OperationEnd, StepWait},
	registration::RecordFacts,
	selection::{Forms, SelectError, SelectRequest, Selection, SpendKind, Want, select},
	unload_groups::{UnloadTarget, divide_into_unloads},
};

/// The next phase of an offload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
	/// Unload these entries to the external account.
	PayOut(Selection),
	/// Recycle these coins into entries of the purse.
	Recycle(Vec<Asset>),
	/// Entries or coins that would cover the rest are not usable yet.
	Wait(StepWait),
	/// No unload token is free. The next ones come with the next token period.
	AwaitToken,
	/// An unload has no final result yet. What it pays out counts only then, and a plan
	/// before that would pay it a second time.
	AwaitResult,
	/// The amount is paid out.
	Done,
	/// Nothing in the purse covers the rest, or a transaction of the offload failed for
	/// good.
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

/// Plans one offload on one state of the wallet. The same state always gives the same phase.
pub struct OffloadPlanner<'a> {
	/// The state of the wallet.
	pub facts: WalletFacts<'a>,
	/// The key of the offload's operation.
	pub key: &'a OpKey,
	/// What the offload was asked to do.
	pub offload: &'a Offload,
}

impl OffloadPlanner<'_> {
	/// What the offload does next.
	pub fn next_phase(&self) -> Phase {
		let view = self.facts.view;
		let records = || view.registrations().operation_records(self.key);
		if records().any(is_open_unload) {
			return Phase::AwaitResult;
		}
		let remaining = self.offload.amount.saturating_sub(paid_out_value(view, self.key));
		if remaining == 0 {
			return Phase::Done;
		}
		if view.operation(self.key).is_some_and(|operation| operation.cancel_requested) {
			// A recycling can still be open.
			let is_one_open = records().any(RecordFacts::is_open);
			return if is_one_open { Phase::Wait(StepWait::NextRun) } else { Phase::Cancelled };
		}
		// The policy of the transaction has retried it until its deadline already.
		if records().any(RecordFacts::has_failed) {
			return Phase::Failed;
		}
		self.plan_remaining(remaining)
	}

	/// The phase that brings the offload closer to the `remaining` cents. The order is that of
	/// both apps: the entries that are ready, then all entries, then coins.
	fn plan_remaining(&self, remaining: u64) -> Phase {
		let holdings = self.holdings();
		if total_value(&holdings.usable_entries) >= remaining {
			return self.plan_payout(remaining);
		}
		let deficit = remaining.saturating_sub(total_value(&holdings.all_entries()));
		if deficit == 0 {
			return Phase::Wait(wait_for_entries(&holdings));
		}
		plan_recycling(&holdings, deficit)
	}

	/// The unload of `remaining` cents, for which the usable entries are enough.
	fn plan_payout(&self, remaining: u64) -> Phase {
		match self.select_entries(remaining) {
			Ok(selection) => Phase::PayOut(selection),
			Err(SelectError::NoUnloadToken) => Phase::AwaitToken,
			Err(SelectError::InsufficientFunds { .. } | SelectError::ZeroAmount) => Phase::Failed,
		}
	}

	/// The usable entries that cover `amount` cents.
	fn select_entries(&self, amount: u64) -> Result<Selection, SelectError> {
		let request = SelectRequest {
			purse: self.offload.from,
			want: Want::Amount(amount),
			forms: Forms::EntriesOnly,
			kind: SpendKind::from(self.offload.initiator),
			may_take_held_back: self.takes_held_back(),
		};
		select(self.facts, request)
	}

	/// Whether the free tokens are enough for the unloads of the whole amount. That is so
	/// also while nobody knows how many are free.
	///
	/// Entries whose ring is not known yet, also those that coins become, count as if all of
	/// one denomination land in one ring. The offload can need more tokens later, and then
	/// waits for the next token period.
	pub fn has_enough_tokens(&self) -> bool {
		let WalletFacts { view, quota, params, .. } = self.facts;
		let Some(quota) = quota else { return true };
		let (amount, holdings) = (self.offload.amount, self.holdings());
		if total_value(&holdings.usable_entries) >= amount {
			return self.select_entries(amount) != Err(SelectError::NoUnloadToken);
		}
		let mut unloaded = pick_largest(&holdings.all_entries(), amount);
		let deficit = amount.saturating_sub(total_value(&unloaded));
		unloaded.extend(pick_largest(&holdings.recyclable_coins, deficit));
		let target = UnloadTarget::ExternalAsset;
		let unloads = divide_into_unloads(&unloaded, amount, target, view, params);
		unloads.len() <= quota.count_tokens_for_new_operation(view)
	}
}

/// Whether `facts` is an unload without a final result. A record whose call cannot be read
/// counts as one.
fn is_open_unload(facts: &RecordFacts) -> bool {
	facts.is_open() && facts.params().is_none_or(|params| params.call().is_unload())
}

/// The wait for entries that cover the amount once they are usable. An arriving entry can
/// become usable in any block, so there is a time only when all of them wait for one.
fn wait_for_entries(holdings: &Holdings) -> StepWait {
	let first_ready_at = holdings.first_ready_at().filter(|_| holdings.arriving_entries.is_empty());
	first_ready_at.map_or(StepWait::NextRun, StepWait::Until)
}

/// The recycling that makes up a `deficit` of cents, or the wait for coins that would.
fn plan_recycling(holdings: &Holdings, deficit: u64) -> Phase {
	let recyclable = total_value(&holdings.recyclable_coins);
	if recyclable >= deficit {
		let coins = pick_largest(&holdings.recyclable_coins, deficit);
		return Phase::Recycle(coins.into_iter().map(|coin| coin.asset).collect());
	}
	if recyclable + total_value(&holdings.arriving_coins) >= deficit {
		return Phase::Wait(StepWait::NextRun);
	}
	Phase::Failed
}

/// The largest of `assets` that together are worth at least `value` cents, or all of them.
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
