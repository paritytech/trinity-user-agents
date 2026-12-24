//! The assets a selection may take, in the order it takes them.

use core::cmp::{Ordering, Reverse};

use super::{Forms, SelectRequest};
use crate::coinage::{
	Asset, ChainParams, Exponent, Snapshot,
	classification::{Arriving, Selectability, classify},
	ledger::AssetRecord,
};

/// One asset selection may take.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
	/// The coin or entry.
	pub asset: Asset,
	/// Its denomination.
	pub exponent: Exponent,
	/// The ring of an entry and the ring's revision.
	pub ring: Option<(u32, u32)>,
	/// The age of a coin; zero for an entry.
	age: u32,
	/// An entry that no readiness rule holds for yet.
	gaining_privacy: bool,
}

/// The candidates of one purse, each list in selection's order.
pub struct Candidates {
	/// Those usable at once.
	pub usable_now: Vec<Candidate>,
	/// Those whose transaction would wait.
	pub usable_later: Vec<Candidate>,
}

impl Candidates {
	/// Every candidate, those usable now first.
	pub fn all(&self) -> Vec<Candidate> {
		self.usable_now.iter().chain(&self.usable_later).copied().collect()
	}
}

/// When a candidate can be spent.
enum Usable {
	Now,
	Later,
}

/// The assets of the purse that `request` may take.
pub fn find_candidates(
	view: &Snapshot,
	request: &SelectRequest,
	now: u64,
	params: &ChainParams,
) -> Candidates {
	let (mut usable_now, mut usable_later) = (Vec::new(), Vec::new());
	for record in view.assets(request.purse) {
		let selectability = classify(&record.asset, view, now, params).selectability;
		let candidate = build_candidate(record, selectability, view);
		match usable(&record.asset, selectability, request) {
			Some(Usable::Now) => usable_now.push(candidate),
			Some(Usable::Later) => usable_later.push(candidate),
			None => {},
		}
	}
	usable_now.sort_by(compare_candidates);
	usable_later.sort_by(compare_candidates);
	Candidates { usable_now, usable_later }
}

fn build_candidate(
	record: &AssetRecord,
	selectability: Selectability,
	view: &Snapshot,
) -> Candidate {
	let AssetRecord { asset, exponent } = *record;
	let is_held_back = matches!(selectability, Selectability::HeldBack(_));
	Candidate {
		asset,
		exponent,
		ring: view.entry_in_ring(&asset).map(|place| (place.ring, place.revision)),
		age: view.coin_on_chain(&asset).map_or(0, |coin| coin.age),
		gaining_privacy: is_entry(&asset) && is_held_back,
	}
}

/// When `request` may spend `asset`; none when it may not take it.
fn usable(asset: &Asset, selectability: Selectability, request: &SelectRequest) -> Option<Usable> {
	if request.forms == Forms::EntriesOnly && !is_entry(asset) {
		return None;
	}
	match selectability {
		Selectability::Now => Some(Usable::Now),
		Selectability::HeldBack(_) => request.held_back.then_some(Usable::Now),
		Selectability::Arriving(Arriving::Locked) if !is_entry(asset) => Some(Usable::Later),
		Selectability::Arriving(_) | Selectability::Never => None,
	}
}

/// Entries still gaining privacy come after everything else, then the largest
/// exponent first, then the older coin first, then by asset.
fn compare_candidates(first: &Candidate, second: &Candidate) -> Ordering {
	let order = |candidate: &Candidate| {
		let Candidate { asset, exponent, age, gaining_privacy, .. } = *candidate;
		(gaining_privacy, Reverse(exponent), Reverse(age), asset)
	};
	order(first).cmp(&order(second))
}

/// Whether `asset` is a recycler entry.
pub fn is_entry(asset: &Asset) -> bool {
	matches!(asset, Asset::Entry { .. })
}

/// What `candidates` are worth together, in cents.
pub fn total_value(candidates: &[Candidate]) -> u64 {
	candidates.iter().map(|candidate| candidate.exponent.value()).sum()
}
