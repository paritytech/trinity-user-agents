//! F3 · Offload phases: moving an amount out of a purse into the external
//! asset, planned one phase at a time.
//!
//! Each phase registers its transactions under the offload's own key. The next
//! phase is planned from what a later block shows, so an offload has no
//! dependencies between its own transactions (invariant 2). The phase is read from
//! the offload's records, so a restart resumes where they stand (invariant 4).

mod begin;
mod holdings;
mod plan;
mod progress;

pub use begin::begin;
pub use plan::{Phase, plan};
pub use progress::{advance, resume_due};

use parity_scale_codec::{Decode, Encode};

use super::{
	Asset, ChainParams, HeldBackSpend, Initiator, PurseId, Snapshot,
	classification::{Selectability, classify},
	ledger::total_value,
	operation::OpKey,
	record_params::Call,
	registration::RecordFacts,
};

/// What one offload was asked to do, stored as its operation's arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Offload {
	/// The purse it offloads from.
	pub from: PurseId,
	/// How many cents.
	pub amount: u64,
	/// The external asset's account that receives them.
	pub to: [u8; 32],
	/// Who asked.
	pub initiator: Initiator,
	/// The user confirmed spending held-back value.
	pub confirmed: bool,
}

/// The value the offload's offboarding transactions have delivered, on a
/// stable verdict (B4 invariant 6): their inputs less their reloaded change.
pub fn offboarded(view: &Snapshot, key: &OpKey) -> u64 {
	view.registrations()
		.operation_records(key)
		.filter(|facts| facts.has_finally_succeeded() && offboards(facts))
		.map(|facts| {
			let value =
				|assets: &[Asset]| total_value(assets.iter().filter_map(|asset| view.asset(asset)));
			value(&facts.assets.inputs).saturating_sub(value(&facts.assets.outputs))
		})
		.sum()
}

/// Whether the transaction of `facts` pays entries out to the external account.
fn offboards(facts: &RecordFacts) -> bool {
	facts
		.params()
		.is_some_and(|params| matches!(params.call, Call::UnloadToExternal(_)))
}

/// Whether the offload needs the user's confirmation before it begins: its
/// initiator's setting is `AfterConfirmation`, it is not confirmed, and the entries
/// of its purse that are ready do not cover its amount. Coins never spare the
/// confirmation, because an offload offboards only entries, and coins reach it
/// through a recycle phase whose entries are then held back.
///
/// A missing unload token is no reason to ask, because no confirmation helps then.
pub fn needs_confirmation(
	view: &Snapshot,
	offload: &Offload,
	now: u64,
	params: &ChainParams,
) -> bool {
	let setting = view.policy().held_back_spend(offload.initiator);
	if offload.confirmed || setting != HeldBackSpend::AfterConfirmation {
		return false;
	}
	let ready_entries = view.assets(offload.from).filter(|record| {
		record.asset.is_entry() &&
			classify(&record.asset, view, now, params).selectability == Selectability::Now
	});
	total_value(ready_entries) < offload.amount
}

#[cfg(test)]
mod tests;
