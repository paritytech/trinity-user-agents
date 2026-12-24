//! The unloads of a spend, each of entries whose proofs verify against one ring
//! revision, and within the chain's caps on its entries and its outputs.

use std::collections::{BTreeMap, VecDeque};

use super::{
	Destination, Output, Planned,
	spend::{Route, records_value},
};
use crate::coinage::{
	ChainParams, Exponent, Snapshot,
	denominations::denominations,
	ledger::{AssetKind, AssetRecord, EntryOnChain},
	record_params::Call,
};

/// The unloads of `entries` that deliver `owed` cents along `route`. What they
/// hold beyond that goes back to the paying purse as change.
///
/// How many outputs an unload has depends on where its value divides into
/// delivered value and change, so it is planned first and cut in half while it
/// has too many.
pub fn plan_unloads(
	entries: &[AssetRecord],
	owed: u64,
	route: &Route,
	view: &Snapshot,
	params: &ChainParams,
) -> Vec<Planned> {
	let max_outputs = params.max_split_outputs() as usize;
	let mut groups = VecDeque::from(unload_groups(entries, view, params));
	let mut owed = owed;
	let mut unloads = Vec::new();
	while let Some(group) = groups.pop_front() {
		let delivered = records_value(&group).min(owed);
		let unload = plan_unload(&group, delivered, route, params);
		if unload.outputs.len() > max_outputs && group.len() > 1 {
			let (first, second) = group.split_at(group.len().div_ceil(2));
			groups.push_front(second.to_vec());
			groups.push_front(first.to_vec());
			continue;
		}
		owed -= delivered;
		unloads.push(unload);
	}
	unloads
}

/// One ring at one revision: entries of one exponent whose proofs verify
/// together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RingKey {
	exponent: Exponent,
	ring_revision: Option<(u32, u32)>,
}

/// The entries of one ring at one revision, cut at the cap on the entries of
/// one unload, in the order of their denomination, ring and identity.
fn unload_groups(
	entries: &[AssetRecord],
	view: &Snapshot,
	params: &ChainParams,
) -> Vec<Vec<AssetRecord>> {
	let mut rings: BTreeMap<RingKey, Vec<AssetRecord>> = BTreeMap::new();
	for entry in entries {
		let ring_revision = view.entry_in_ring(&entry.asset).map(EntryOnChain::ring_revision);
		let ring = RingKey { exponent: entry.exponent, ring_revision };
		rings.entry(ring).or_default().push(*entry);
	}
	let cap = params.max_unload_entries().max(1) as usize;
	let mut groups = Vec::new();
	for mut members in rings.into_values() {
		members.sort_by_key(|entry| entry.asset);
		groups.extend(members.chunks(cap).map(<[AssetRecord]>::to_vec));
	}
	groups
}

/// The unload of `group` that delivers `delivered` cents and keeps the rest as
/// change: as coins, or as entries when the value leaves for an external
/// account.
fn plan_unload(
	group: &[AssetRecord],
	delivered: u64,
	route: &Route,
	params: &ChainParams,
) -> Planned {
	let change = denominations(records_value(group) - delivered, params);
	let inputs = group.iter().map(|entry| entry.asset).collect();
	if let Destination::External(account) = route.to {
		let outputs = change.into_iter().map(|exponent| reloaded_entry(route, exponent)).collect();
		return Planned { call: Call::UnloadToExternal(account), inputs, outputs };
	}
	let delivered = denominations(delivered, params);
	let outputs = delivered
		.into_iter()
		.map(|exponent| route.coin(exponent, true))
		.chain(change.into_iter().map(|exponent| route.coin(exponent, false)))
		.collect();
	Planned { call: Call::UnloadToCoins, inputs, outputs }
}

/// The output for change that goes back into the recycler.
fn reloaded_entry(route: &Route, exponent: Exponent) -> Output {
	Output { kind: AssetKind::Entry, purse: route.source, exponent, delivered: false }
}
