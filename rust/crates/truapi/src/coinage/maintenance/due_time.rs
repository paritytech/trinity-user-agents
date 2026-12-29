//! When the clock alone makes something due.

use core::time::Duration;

use super::rescue::awaits_next_rescue;
use crate::coinage::{
	ChainParams, Snapshot,
	classification::{WalletFacts, is_settled},
	operation::OperationRecord,
	tokens::next_period_start,
};

/// How long it takes until something becomes due by time alone: a ring comes near its end, the
/// stored wait of an operation ends, or a rescue can be tried again. `facts` are the state
/// after everything that is due now has started.
pub fn find_next_due_time(facts: WalletFacts<'_>) -> Option<Duration> {
	let WalletFacts { view, now, params, .. } = facts;
	let next_rescue = awaits_next_rescue(facts).then(|| next_period_start(now, params));
	let times = rescue_times(view, params).chain(ends_of_waits(view)).chain(next_rescue);
	let next = times.filter(|at| *at > now).min()?;
	Some(Duration::from_secs(next - now))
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
	open.filter_map(OperationRecord::waits_until)
}
