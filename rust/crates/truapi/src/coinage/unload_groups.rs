//! How a spend divides its entries into unload transactions. Selection counts the
//! unloads and planning builds a transaction of each, and both use this one
//! division, so their numbers always agree.

use core::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};

use super::{
	Asset, ChainParams, Exponent, Snapshot,
	denominations::denominations,
	ledger::{AssetRecord, total_value},
};

/// What an unload turns the delivered value into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnloadTarget {
	/// Fresh coins.
	Coins,
	/// The external asset. The chain pays it out as one amount, so only the
	/// change becomes outputs of the unload.
	ExternalAsset,
}

/// The entries of one unload transaction, and the outputs it creates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnloadGroup {
	/// The entries, all of one denomination and in one ring.
	pub entries: Vec<Asset>,
	/// The coins that carry the delivered value; none for the external asset.
	pub delivered: Vec<Exponent>,
	/// The outputs that carry the rest of the entries' value.
	pub change: Vec<Exponent>,
}

impl UnloadGroup {
	/// The unload of `entries` that delivers `delivered` cents.
	fn new(
		entries: &[AssetRecord],
		delivered: u64,
		target: UnloadTarget,
		params: &ChainParams,
	) -> Self {
		let delivered_coins = match target {
			UnloadTarget::Coins => denominations(delivered, params),
			UnloadTarget::ExternalAsset => Vec::new(),
		};
		Self {
			entries: entries.iter().map(|entry| entry.asset).collect(),
			delivered: delivered_coins,
			change: denominations(total_value(entries) - delivered, params),
		}
	}

	fn output_count(&self) -> usize {
		self.delivered.len() + self.change.len()
	}
}

/// The unloads of `entries` that deliver `owed` cents to `target`. What the
/// entries hold beyond that is change.
///
/// The largest denominations deliver first, as in the shipped iOS wallet, so the
/// change comes out of the smallest one. How many outputs an unload has depends
/// on where its value divides into delivered value and change. So a group is
/// divided first, and cut in half while it has too many.
pub fn divide_into_unloads(
	entries: &[AssetRecord],
	owed: u64,
	target: UnloadTarget,
	view: &Snapshot,
	params: &ChainParams,
) -> Vec<UnloadGroup> {
	let max_outputs = params.max_split_outputs() as usize;
	let mut waiting = VecDeque::from(group_by_ring(entries, view, params));
	let mut owed = owed;
	let mut unloads = Vec::new();
	while let Some(group) = waiting.pop_front() {
		let delivered = total_value(&group).min(owed);
		let unload = UnloadGroup::new(&group, delivered, target, params);
		if unload.output_count() > max_outputs && group.len() > 1 {
			let (first, second) = group.split_at(group.len().div_ceil(2));
			waiting.push_front(second.to_vec());
			waiting.push_front(first.to_vec());
			continue;
		}
		owed -= delivered;
		unloads.push(unload);
	}
	unloads
}

/// Names the entries that one unload can prove. They have one denomination and are in one
/// ring. The build reads the ring once and proves all of them against that one revision,
/// so the revisions of the last reads do not matter. The largest denomination comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RingKey {
	exponent: Reverse<Exponent>,
	ring: Option<u32>,
}

/// `entries` by their ring, the largest denomination first, cut at the cap on
/// the entries of one unload.
fn group_by_ring(
	entries: &[AssetRecord],
	view: &Snapshot,
	params: &ChainParams,
) -> Vec<Vec<AssetRecord>> {
	let mut rings: BTreeMap<RingKey, Vec<AssetRecord>> = BTreeMap::new();
	for entry in entries {
		let ring = view.entry_in_ring(&entry.asset).map(|on_chain| on_chain.ring);
		let key = RingKey { exponent: Reverse(entry.exponent), ring };
		rings.entry(key).or_default().push(*entry);
	}
	let cap = params.max_unload_entries().max(1) as usize;
	let mut groups = Vec::new();
	for mut members in rings.into_values() {
		members.sort_by_key(|entry| entry.asset);
		groups.extend(members.chunks(cap).map(<[AssetRecord]>::to_vec));
	}
	groups
}
