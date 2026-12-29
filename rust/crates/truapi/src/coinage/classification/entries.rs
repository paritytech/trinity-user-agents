//! The state of a recycler entry: what became of it, and whether it may be
//! selected.

use super::{
	Arriving, AssetClass, AssetState, EntryClass, HeldBack, Selectability, WalletFacts,
	usage::{Presence, Usage, presence_of_absent, usage},
};
use crate::coinage::{
	Asset, ChainParams, Snapshot,
	ledger::{AssetRead, EntryOnChain, Observation},
};

/// How far an entry is from a readiness rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Readiness {
	/// Some rule holds.
	Ready,
	/// No rule holds yet, and one will once the entry has waited long enough.
	Waiting {
		/// When that is, in Unix seconds. None before the ring's root was seen to include
		/// the entry's key, because the wait starts then.
		ready_at: Option<u64>,
	},
	/// No rule holds, and none will by time alone.
	BelowEveryRule,
}

/// The state of `entry`.
pub fn entry_state(entry: &Asset, facts: WalletFacts<'_>) -> AssetState {
	let class = entry_class(entry, facts);
	let selectability = if matches!(class, EntryClass::Minting | EntryClass::Available) {
		unspent_entry_selectability(entry, facts)
	} else {
		Selectability::Never
	};
	AssetState { class: AssetClass::Entry(class), selectability }
}

fn entry_class(entry: &Asset, facts: WalletFacts<'_>) -> EntryClass {
	match usage(entry, facts.view) {
		Usage::Void => EntryClass::Void,
		Usage::Consumed => EntryClass::Consumed,
		Usage::InUse(operation) => EntryClass::InUse(operation),
		Usage::Unused => unused_entry_class(entry, facts),
	}
}

/// The class of an entry that no transaction of this layer consumes.
fn unused_entry_class(entry: &Asset, facts: WalletFacts<'_>) -> EntryClass {
	let WalletFacts { view, now, .. } = facts;
	if view.shows_unloaded_entry(entry) {
		return EntryClass::UnloadedElsewhere;
	}
	let ring_expiry = view.entry_in_ring(entry).and_then(|ring| ring.expires_at);
	if ring_expiry.is_some_and(|expiry| expiry <= now) {
		return EntryClass::Expired;
	}
	match entry_presence(entry, view) {
		Presence::OnChain => EntryClass::Available,
		Presence::Expected => EntryClass::Minting,
		Presence::Gone => EntryClass::Expired,
	}
}

fn entry_presence(entry: &Asset, view: &Snapshot) -> Presence {
	let Some(entry_observation) = view.entry_observation(entry) else { return Presence::Expected };
	let Observation { value, first_seen, .. } = entry_observation.observation;
	if value.shows_asset() {
		Presence::OnChain
	} else {
		presence_of_absent(entry, first_seen.is_some(), view)
	}
}

/// Whether an entry that can still be spent may be selected now. When it may not, the
/// first condition that fails is the reason, the arriving ones before the held-back
/// ones.
fn unspent_entry_selectability(entry: &Asset, facts: WalletFacts<'_>) -> Selectability {
	let Some(observation) = facts.view.entry_observation(entry) else {
		return Selectability::Arriving(Arriving::NeverObserved);
	};
	let Some(on_chain) = observation.observation.value.entry_in_ring() else {
		return Selectability::Arriving(Arriving::Minting);
	};
	if let Some(arriving) = arriving_in_ring(on_chain, facts) {
		return Selectability::Arriving(arriving);
	}
	match readiness(on_chain, observation.included_at, facts) {
		Readiness::Ready => Selectability::Now,
		Readiness::Waiting { .. } => Selectability::HeldBack(HeldBack::MinimumWait),
		Readiness::BelowEveryRule => Selectability::HeldBack(HeldBack::RingBelowThreshold),
	}
}

/// When `entry` becomes ready if its ring stays as it is, in Unix seconds. None when it is
/// ready already, and when time alone does not make it ready or nobody knows when.
///
/// The ring can fill up meanwhile, and then the entry is ready earlier.
pub fn find_ready_time(entry: &Asset, facts: WalletFacts<'_>) -> Option<u64> {
	let observation = facts.view.entry_observation(entry)?;
	let on_chain = observation.observation.value.entry_in_ring()?;
	match readiness(on_chain, observation.included_at, facts) {
		Readiness::Waiting { ready_at } => ready_at,
		Readiness::Ready | Readiness::BelowEveryRule => None,
	}
}

/// Why an entry in a ring cannot be spent yet whatever the policy says, if there is
/// a reason.
fn arriving_in_ring(entry: &EntryOnChain, facts: WalletFacts<'_>) -> Option<Arriving> {
	let WalletFacts { now, params, .. } = facts;
	if entry.locked_until.is_some_and(|until| until > now) {
		Some(Arriving::Locked)
	} else if !entry.key_included(params.config().ring_page_size) {
		Some(Arriving::NotIncluded)
	} else if is_left_to_rescue(entry, now, params) {
		Some(Arriving::RescueMargin)
	} else {
		None
	}
}

/// Whether the ring of an entry ends so soon that only the rescue sweep unloads it.
pub fn is_left_to_rescue(entry: &EntryOnChain, now: u64, params: &ChainParams) -> bool {
	let margin = params.config().rescue_margin.as_secs();
	entry.expires_at.is_some_and(|expiry| expiry.saturating_sub(margin) <= now)
}

/// Compares the shortest waiting time that a rule of the policy gives with the time
/// since `included_at`, when the entry's key was first seen included in its ring's
/// root.
fn readiness(entry: &EntryOnChain, included_at: Option<u64>, facts: WalletFacts<'_>) -> Readiness {
	let ring = entry.occupancy(facts.params.ring_size());
	let rules = facts.view.policy().values().ready_when.iter();
	let shortest_wait = rules.filter_map(|rule| rule.waiting_time(&ring)).min();
	let Some(wait) = shortest_wait else { return Readiness::BelowEveryRule };
	let ready_at = included_at.map(|at| at.saturating_add(wait.as_secs()));
	if ready_at.is_some_and(|ready_at| ready_at <= facts.now) {
		Readiness::Ready
	} else {
		Readiness::Waiting { ready_at }
	}
}
