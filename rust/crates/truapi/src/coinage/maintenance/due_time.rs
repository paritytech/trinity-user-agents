//! When the clock alone makes something due.

use super::rescue::awaits_next_rescue;
use crate::coinage::{
	ChainParams, Snapshot, classification::is_settled, operation::StepWait,
	tokens::next_period_start,
};

/// The earliest time after `now` at which something becomes due from the current
/// records, in Unix seconds: a ring that reaches its rescue margin, the end of a
/// stored wait, or the next try of a rescue.
pub fn next_due_time(view: &Snapshot, now: u64, params: &ChainParams) -> Option<u64> {
	let next_rescue = awaits_next_rescue(view, now, params).then(|| next_period_start(now, params));
	rescue_times(view, params)
		.chain(wait_ends(view))
		.chain(next_rescue)
		.filter(|at| *at > now)
		.min()
}

/// When the ring of each entry that the layer still holds reaches its rescue
/// margin.
fn rescue_times(view: &Snapshot, params: &ChainParams) -> impl Iterator<Item = u64> {
	let margin = params.config().rescue_margin.as_secs();
	let held = view
		.all_assets()
		.map(|record| record.asset)
		.filter(|asset| !is_settled(asset, view) && !view.shows_unloaded_entry(asset));
	held.filter_map(|asset| view.entry_in_ring(&asset)?.expires_at)
		.map(move |expiry| expiry.saturating_sub(margin))
}

/// When the stored wait of each open operation ends.
fn wait_ends(view: &Snapshot) -> impl Iterator<Item = u64> {
	view.operations()
		.filter(|operation| operation.end.is_none())
		.filter_map(|operation| match operation.step_wait? {
			StepWait::Until(at) => Some(at),
			StepWait::NextRun => None,
		})
}
