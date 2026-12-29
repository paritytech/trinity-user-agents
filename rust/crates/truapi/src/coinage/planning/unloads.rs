//! The unloads of a spend, one planned transaction for each unload group.

use super::{Destination, PlannedTransaction, spend::Route};
use crate::coinage::{
	ChainParams, Snapshot,
	ledger::AssetRecord,
	record_params::Call,
	unload_groups::{UnloadGroup, divide_into_unloads},
};

/// The unloads of `entries` that deliver `owed` cents along `route`. What they
/// hold beyond that goes back to the paying purse as change.
pub fn plan_unloads(
	entries: &[AssetRecord],
	owed: u64,
	route: &Route,
	view: &Snapshot,
	params: &ChainParams,
) -> Vec<PlannedTransaction> {
	let unloads = divide_into_unloads(entries, owed, route.unload_target(), view, params);
	unloads.into_iter().map(|unload| plan_unload(unload, route)).collect()
}

/// The unload of `group`. Its change becomes coins, or entries when the value
/// leaves for an external account.
fn plan_unload(group: UnloadGroup, route: &Route) -> PlannedTransaction {
	let UnloadGroup { entries: inputs, delivered, change } = group;
	if let Destination::External(account) = route.destination() {
		let outputs = change.into_iter().map(|exponent| route.change_entry(exponent)).collect();
		return PlannedTransaction { call: Call::UnloadToExternal(account), inputs, outputs };
	}
	let delivered = delivered.into_iter().map(|exponent| route.delivered_coin(exponent));
	let change = change.into_iter().map(|exponent| route.change_coin(exponent));
	let outputs = delivered.chain(change).collect();
	PlannedTransaction { call: Call::UnloadToCoins, inputs, outputs }
}
