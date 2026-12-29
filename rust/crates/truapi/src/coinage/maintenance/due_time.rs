//! When the clock alone makes something due.

use super::rescue::awaits_next_rescue;
use crate::coinage::{
	ChainParams, Snapshot,
	classification::{WalletFacts, is_settled},
	operation::StepWait,
	tokens::next_period_start,
};

/// The earliest time from now on at which something becomes due, in Unix seconds: a ring
/// comes near its end, the stored wait of an operation ends, or a rescue can be tried again.
/// `facts` are the state after everything that is due now has started.
pub fn find_next_due_time(facts: WalletFacts<'_>) -> Option<u64> {
	let WalletFacts { view, now, params, .. } = facts;
	let next_rescue = awaits_next_rescue(facts).then(|| next_period_start(now, params));
	rescue_times(view, params)
		.chain(ends_of_waits(view))
		.chain(next_rescue)
		.filter(|at| *at > now)
		.min()
}

/// When the ring of each entry that the layer still holds comes so near its end that the
/// entry has to be rescued.
fn rescue_times(view: &Snapshot, params: &ChainParams) -> impl Iterator<Item = u64> {
	let margin = params.config().rescue_margin.as_secs();
	let assets = view.all_assets().map(|record| record.asset);
	let held = assets.filter(|asset| !is_settled(asset, view) && !view.shows_unloaded_entry(asset));
	let ends_of_rings = held.filter_map(|asset| view.entry_in_ring(&asset)?.expires_at);
	ends_of_rings.map(move |end| end.saturating_sub(margin))
}

/// When the stored wait of each open operation ends.
fn ends_of_waits(view: &Snapshot) -> impl Iterator<Item = u64> {
	let open = view.operations().filter(|operation| operation.end.is_none());
	open.filter_map(|operation| match operation.step_wait? {
		StepWait::Until(at) => Some(at),
		StepWait::NextRun => None,
	})
}
