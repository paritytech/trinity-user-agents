//! The assets a selection may take, in the order it takes them.

use core::cmp::{Ordering, Reverse};

use super::{Forms, SelectRequest};
use crate::coinage::{
	Snapshot,
	classification::{Arriving, ClassifiedAsset, Selectability, WalletFacts, classify_purse},
	ledger::{AssetRecord, total_value},
};

/// One asset selection may take.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
	/// The coin or entry.
	record: AssetRecord,
	/// The age of a coin; none for an entry.
	age: Option<u32>,
	/// An entry that no readiness rule holds for yet.
	gaining_privacy: bool,
}

impl Candidate {
	/// The coin or entry.
	pub fn record(&self) -> &AssetRecord {
		&self.record
	}

	/// What it is worth, in cents.
	pub fn value(&self) -> u64 {
		self.record.exponent.value()
	}

	/// Whether it is an entry, and not a coin.
	pub fn is_entry(&self) -> bool {
		self.record.asset.is_entry()
	}
}

/// The candidates of one purse, each list in selection's order.
pub struct Candidates {
	/// Those usable at once.
	usable_now: Vec<Candidate>,
	/// Those whose transaction would wait.
	usable_later: Vec<Candidate>,
}

impl Candidates {
	/// Those usable at once.
	pub fn usable_now(&self) -> Vec<Candidate> {
		self.usable_now.clone()
	}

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
pub fn find_candidates(facts: WalletFacts<'_>, request: &SelectRequest) -> Candidates {
	let (mut usable_now, mut usable_later) = (Vec::new(), Vec::new());
	let assets = classify_purse(facts, request.purse);
	for asset in &assets {
		let candidate = build_candidate(asset, facts.view);
		match spend_timing(asset, request) {
			Some(SpendTiming::Now) => usable_now.push(candidate),
			Some(SpendTiming::Later) => usable_later.push(candidate),
			None => {},
		}
	}
	usable_now.sort_by(compare_candidates);
	usable_later.sort_by(compare_candidates);
	Candidates { usable_now, usable_later }
}

fn build_candidate(asset: &ClassifiedAsset, view: &Snapshot) -> Candidate {
	let record = *asset.record();
	let is_held_back = matches!(asset.selectability(), Selectability::HeldBack(_));
	Candidate {
		record,
		age: view.coin_on_chain(&record.asset).map(|coin| coin.age),
		gaining_privacy: record.asset.is_entry() && is_held_back,
	}
}

/// When `request` may spend `asset`; none when it may not take it.
fn spend_timing(asset: &ClassifiedAsset, request: &SelectRequest) -> Option<SpendTiming> {
	let is_entry = asset.record().asset.is_entry();
	if request.forms == Forms::EntriesOnly && !is_entry {
		return None;
	}
	match asset.selectability() {
		Selectability::Now => Some(SpendTiming::Now),
		Selectability::HeldBack(_) => request.may_take_held_back.then_some(SpendTiming::Now),
		Selectability::Arriving(Arriving::Locked) if !is_entry => Some(SpendTiming::Later),
		Selectability::Arriving(_) | Selectability::Never => None,
	}
}

/// Entries still gaining privacy come after everything else, then the largest
/// exponent first, then the older coin first, then by asset. An entry has no age, and
/// comes after the coins of its exponent.
fn compare_candidates(first: &Candidate, second: &Candidate) -> Ordering {
	let order = |candidate: &Candidate| {
		let Candidate { record: AssetRecord { asset, exponent }, age, gaining_privacy } =
			*candidate;
		// `None` is below every age, so it is last in the reversed order.
		(gaining_privacy, Reverse(exponent), Reverse(age), asset)
	};
	order(first).cmp(&order(second))
}

/// What `candidates` are worth together, in cents.
pub fn candidates_value(candidates: &[Candidate]) -> u64 {
	total_value(candidates.iter().map(Candidate::record))
}
