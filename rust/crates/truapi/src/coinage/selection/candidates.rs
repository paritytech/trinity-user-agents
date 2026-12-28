//! The assets a selection may take, in the order it takes them.

use core::cmp::{Ordering, Reverse};

use super::{Forms, SelectRequest};
use crate::coinage::{
	Asset, ChainParams, Snapshot,
	classification::{Arriving, ClassifiedAsset, Selectability, classify_purse},
	ledger::{AssetRecord, total_value},
	tokens::UnloadQuota,
};

/// One asset selection may take.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
	/// The coin or entry.
	pub record: AssetRecord,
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
enum SpendTiming {
	Now,
	Later,
}

/// The assets of the purse that `request` may take.
pub fn find_candidates(
	view: &Snapshot,
	request: &SelectRequest,
	quota: Option<&UnloadQuota>,
	now: u64,
	params: &ChainParams,
) -> Candidates {
	let (mut usable_now, mut usable_later) = (Vec::new(), Vec::new());
	let assets = classify_purse(view, request.purse, quota, now, params);
	for ClassifiedAsset { record, state } in assets {
		let selectability = state.selectability;
		let candidate = build_candidate(record, selectability, view);
		match spend_timing(&record.asset, selectability, request) {
			Some(SpendTiming::Now) => usable_now.push(candidate),
			Some(SpendTiming::Later) => usable_later.push(candidate),
			None => {},
		}
	}
	usable_now.sort_by(compare_candidates);
	usable_later.sort_by(compare_candidates);
	Candidates { usable_now, usable_later }
}

fn build_candidate(
	record: AssetRecord,
	selectability: Selectability,
	view: &Snapshot,
) -> Candidate {
	let is_held_back = matches!(selectability, Selectability::HeldBack(_));
	Candidate {
		record,
		age: view.coin_on_chain(&record.asset).map_or(0, |coin| coin.age),
		gaining_privacy: record.asset.is_entry() && is_held_back,
	}
}

/// When `request` may spend `asset`; none when it may not take it.
fn spend_timing(
	asset: &Asset,
	selectability: Selectability,
	request: &SelectRequest,
) -> Option<SpendTiming> {
	if request.forms == Forms::EntriesOnly && !asset.is_entry() {
		return None;
	}
	match selectability {
		Selectability::Now => Some(SpendTiming::Now),
		Selectability::HeldBack(_) => request.held_back.then_some(SpendTiming::Now),
		Selectability::Arriving(Arriving::Locked) if !asset.is_entry() => Some(SpendTiming::Later),
		Selectability::Arriving(_) | Selectability::Never => None,
	}
}

/// Entries still gaining privacy come after everything else, then the largest
/// exponent first, then the older coin first, then by asset.
fn compare_candidates(first: &Candidate, second: &Candidate) -> Ordering {
	let order = |candidate: &Candidate| {
		let Candidate { record: AssetRecord { asset, exponent }, age, gaining_privacy } =
			*candidate;
		(gaining_privacy, Reverse(exponent), Reverse(age), asset)
	};
	order(first).cmp(&order(second))
}

/// What `candidates` are worth together, in cents.
pub fn candidates_value(candidates: &[Candidate]) -> u64 {
	total_value(candidates.iter().map(|candidate| &candidate.record))
}
