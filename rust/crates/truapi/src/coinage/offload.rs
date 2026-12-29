//! Offloads: payments to an account of the external asset, which is the asset behind the coins.
//!
//! Only recycler entries can be unloaded into the external asset, coins cannot. So an
//! offload runs in steps, one after the other:
//!
//! 1. When the entries of the purse that it may use cover the amount, they are paid out.
//! 2. Otherwise it recycles coins into entries, the largest first, and waits until these can be
//!    unloaded. Then it pays out.
//! 3. When every unload has succeeded finally, it is done. If one failed, or if nothing in the
//!    purse covers the rest, it ends short of its amount.
//!
//! [`OffloadPlanner`] decides the next step from what is stored, so an offload goes on where
//! it stands after a restart. [`begin`] records it, the caller runs the first step
//! with [`advance`], and [`resume_due`] runs the later ones at each block. An offload that
//! waits for a known time is not planned before that.

mod begin;
mod holdings;
mod planner;
mod progress;

pub use begin::begin;
pub use planner::{OffloadPlanner, OffloadStep};
pub use progress::{advance, resume_due};

use parity_scale_codec::{Decode, Encode};
use subxt::utils::AccountId32;

use super::{
	Asset, HeldBackSpend, Initiator, PurseId, Snapshot,
	classification::{ClassifiedAsset, Selectability, WalletFacts, classify_purse},
	ledger::total_value,
	operation::OpKey,
	record_params::Call,
	registration::RecordFacts,
};

/// What one offload was asked to do, stored as its operation's arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Offload {
	/// The purse that pays.
	pub from: PurseId,
	/// How many cents.
	pub amount: u64,
	/// The account of the external asset that receives them.
	pub to: AccountId32,
	/// Who asked for it.
	pub initiator: Initiator,
	/// Whether the user confirmed that it takes held-back value.
	pub held_back_confirmed: bool,
}

/// How many cents the unloads of the offload `key` have paid out for good. None when the stored
/// parameters of one of its transactions that have ended do not decode, because nobody knows
/// what that one has paid out.
pub fn paid_out_value(view: &Snapshot, key: &OpKey) -> Option<u64> {
	let records = view.registrations().operation_records(key);
	let ended = records.filter(|facts| !facts.is_open());
	ended.map(|facts| value_paid_out_by(facts, view)).sum()
}

/// What the ended transaction `facts` has paid out to an external account. None when its
/// parameters do not decode.
fn value_paid_out_by(facts: &RecordFacts, view: &Snapshot) -> Option<u64> {
	let is_payout = matches!(facts.params()?.call(), Call::UnloadToExternal(_));
	let has_paid_out = is_payout && facts.has_finally_succeeded();
	Some(if has_paid_out { value_of_payout(facts, view) } else { 0 })
}

/// What the unload `facts` pays out: the value of its entries, less the change that it loads
/// again.
fn value_of_payout(facts: &RecordFacts, view: &Snapshot) -> u64 {
	let value = |assets: &[Asset]| total_value(assets.iter().filter_map(|asset| view.asset(asset)));
	value(&facts.assets.inputs).saturating_sub(value(&facts.assets.outputs))
}

/// Whether the user has to confirm `offload` before it begins. That is so when the entries
/// that are ready do not cover it, the policy lets it take held-back value after a
/// confirmation, and there is none yet.
///
/// Coins never spare the confirmation. They are recycled first, and the policy holds the new
/// entries back. A missing unload token is no reason to ask, because no confirmation helps
/// then.
pub fn needs_confirmation(facts: WalletFacts<'_>, offload: &Offload) -> bool {
	let setting = facts.view.policy().held_back_spend(offload.initiator);
	if offload.held_back_confirmed || setting != HeldBackSpend::AfterConfirmation {
		return false;
	}
	let assets = classify_purse(facts, offload.from);
	let is_ready_entry = |asset: &&ClassifiedAsset| {
		asset.record().asset.is_entry() && asset.selectability() == Selectability::Now
	};
	let ready_entries = assets.iter().filter(is_ready_entry);
	total_value(ready_entries.map(ClassifiedAsset::record)) < offload.amount
}

#[cfg(test)]
mod tests;
