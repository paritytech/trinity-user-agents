//! The state of a recycler entry: its place in its ring, what this layer's
//! transactions did with it, and whether it may be selected.

use super::{
	Arriving, EntryLocal, HeldBack, Presence, RingAxis, Selectability, Usage, is_never_observed,
	presence, usage,
};
use crate::coinage::{
	Asset, ChainParams, Snapshot,
	ledger::{EntryOnChain, Subject},
	policy::{PrivacyPolicy, RingOccupancy},
};

/// An entry's two axes and its selectability.
pub struct EntryState {
	/// Its ring axis.
	pub ring: RingAxis,
	/// Its local axis.
	pub local: EntryLocal,
	/// Whether, and why not, it may be selected now.
	pub selectability: Selectability,
}

/// How far an entry is from a readiness rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Readiness {
	/// Some rule holds.
	Ready,
	/// No rule holds yet, and one will once enough time has passed.
	DwellPending,
	/// No rule holds, and none will by time alone.
	BelowEveryRule,
}

/// The state of `entry` at `now` under the effective policy `policy`.
pub fn entry_state(
	entry: &Asset,
	view: &Snapshot,
	policy: &PrivacyPolicy,
	now: u64,
	params: &ChainParams,
) -> EntryState {
	let observation = view.observation(&Subject::Asset(*entry));
	let included_at = observation.and_then(|observation| observation.included_at);
	let place = view.entry_in_ring(entry);
	let readiness = place.map(|place| readiness(place, included_at, policy, now, params));
	let ring = match place.zip(readiness) {
		Some((place, readiness)) => ring_axis(place, readiness, now),
		None if presence(entry, view) == Presence::Gone => RingAxis::Expired,
		None => RingAxis::Missing,
	};
	let local = entry_local(entry, view);
	let selectability = if ring == RingAxis::Expired || !is_free(&local) {
		Selectability::Never
	} else if is_never_observed(observation) {
		Selectability::Arriving(Arriving::NeverObserved)
	} else {
		place.zip(readiness).map_or(
			Selectability::Arriving(Arriving::Minting),
			|(place, readiness)| selectability_in_ring(place, readiness, now, params),
		)
	};
	EntryState { ring, local, selectability }
}

/// The ring axis of an entry whose key is in a ring.
fn ring_axis(place: &EntryOnChain, readiness: Readiness, now: u64) -> RingAxis {
	if place.expires_at.is_some_and(|expiry| expiry <= now) {
		return RingAxis::Expired;
	}
	match readiness {
		Readiness::Ready => RingAxis::Ready,
		Readiness::BelowEveryRule if place.closed => RingAxis::Degraded(place.members),
		Readiness::BelowEveryRule | Readiness::DwellPending => RingAxis::Waiting,
	}
}

fn entry_local(entry: &Asset, view: &Snapshot) -> EntryLocal {
	match usage(entry, view) {
		Usage::Void => EntryLocal::Void,
		Usage::Consumed => EntryLocal::Consumed,
		Usage::InUse(operation) => EntryLocal::InUse(operation),
		Usage::Unused if view.shows_unloaded_entry(entry) => EntryLocal::UnloadedElsewhere,
		Usage::Unused if presence(entry, view) == Presence::Expected => EntryLocal::Minting,
		Usage::Unused => EntryLocal::Available,
	}
}

/// Whether no transaction holds the entry and nothing keeps it from being
/// spent later.
fn is_free(local: &EntryLocal) -> bool {
	matches!(local, EntryLocal::Minting | EntryLocal::Available)
}

/// The selectability of a free entry in a ring that has not expired: the first
/// condition that fails, the arriving ones before the held-back ones.
fn selectability_in_ring(
	place: &EntryOnChain,
	readiness: Readiness,
	now: u64,
	params: &ChainParams,
) -> Selectability {
	if let Some(arriving) = arriving_in_ring(place, now, params) {
		return Selectability::Arriving(arriving);
	}
	match readiness {
		Readiness::Ready => Selectability::Now,
		Readiness::DwellPending => Selectability::HeldBack(HeldBack::Dwell),
		Readiness::BelowEveryRule => Selectability::HeldBack(HeldBack::RingBelowThreshold),
	}
}

/// Why an entry in a ring is unavailable whatever the policy says, if it is.
fn arriving_in_ring(place: &EntryOnChain, now: u64, params: &ChainParams) -> Option<Arriving> {
	let config = params.config();
	let is_due_for_rescue =
		|expiry: u64| expiry.saturating_sub(config.rescue_margin.as_secs()) <= now;
	if place.locked_until.is_some_and(|until| until > now) {
		Some(Arriving::Locked)
	} else if !place.key_included(config.ring_page_size) {
		Some(Arriving::NotIncluded)
	} else if place.expires_at.is_some_and(is_due_for_rescue) {
		Some(Arriving::RescueMargin)
	} else {
		None
	}
}

/// Compares the shortest waiting time that a rule of `policy` gives with the
/// time since the entry's key was first seen included in its ring's root.
fn readiness(
	place: &EntryOnChain,
	included_at: Option<u64>,
	policy: &PrivacyPolicy,
	now: u64,
	params: &ChainParams,
) -> Readiness {
	let EntryOnChain { included, unloaded, .. } = *place;
	let ring = RingOccupancy { size: params.ring_size(), included, unloaded };
	let shortest_wait = policy.ready_when.iter().filter_map(|rule| rule.waiting_time(&ring)).min();
	let Some(wait) = shortest_wait else { return Readiness::BelowEveryRule };
	if included_at.is_some_and(|at| at.saturating_add(wait.as_secs()) <= now) {
		Readiness::Ready
	} else {
		Readiness::DwellPending
	}
}
