//! The state of a recycler entry: how far it is in its ring, what this layer's
//! transactions did with it, and whether it may be selected.

use super::{
	Arriving, EntryLocal, HeldBack, RingAxis, Selectability, is_never_observed,
	usage::{Presence, Usage, presence, usage},
};
use crate::coinage::{
	Asset, ChainParams, Snapshot,
	ledger::{EntryOnChain, Observation, Subject},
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
	DwellPending {
		/// When that is, in Unix seconds; none before the ring's root was seen to
		/// include the key.
		ready_at: Option<u64>,
	},
	/// No rule holds, and none will by time alone.
	BelowEveryRule,
}

/// An entry in its ring, and how far it is from being ready there.
struct EntryInRing<'a> {
	on_chain: &'a EntryOnChain,
	readiness: Readiness,
}

/// The state of `entry` at `now`.
pub fn entry_state(entry: &Asset, view: &Snapshot, now: u64, params: &ChainParams) -> EntryState {
	let observation = view.observation(&Subject::Asset(*entry));
	let in_ring = observation.and_then(|observation| find_in_ring(observation, view, now, params));
	let ring = match &in_ring {
		Some(entry) => ring_axis(entry, now),
		None if presence(entry, view) == Presence::Gone => RingAxis::Expired,
		None => RingAxis::Missing,
	};
	let local = entry_local(entry, view);
	let selectability = if ring == RingAxis::Expired || !is_free(&local) {
		Selectability::Never
	} else if is_never_observed(observation) {
		Selectability::Arriving(Arriving::NeverObserved)
	} else {
		free_entry_selectability(in_ring.as_ref(), now, params)
	};
	EntryState { ring, local, selectability }
}

/// When `entry`, for which no readiness rule holds yet, becomes ready by time
/// alone, in Unix seconds; none when that is not known.
pub fn find_ready_time(
	entry: &Asset,
	view: &Snapshot,
	now: u64,
	params: &ChainParams,
) -> Option<u64> {
	let observation = view.observation(&Subject::Asset(*entry))?;
	match find_in_ring(observation, view, now, params)?.readiness {
		Readiness::DwellPending { ready_at } => ready_at,
		Readiness::Ready | Readiness::BelowEveryRule => None,
	}
}

/// The entry in its ring, as `observation` shows it; none when its key is in no
/// ring.
fn find_in_ring<'a>(
	observation: &'a Observation,
	view: &Snapshot,
	now: u64,
	params: &ChainParams,
) -> Option<EntryInRing<'a>> {
	let on_chain = observation.entry_in_ring()?;
	let readiness = readiness(on_chain, observation.included_at, view.policy(), now, params);
	Some(EntryInRing { on_chain, readiness })
}

/// The ring axis of an entry whose key is in a ring.
fn ring_axis(entry: &EntryInRing<'_>, now: u64) -> RingAxis {
	let EntryInRing { on_chain, readiness } = entry;
	if on_chain.expires_at.is_some_and(|expiry| expiry <= now) {
		return RingAxis::Expired;
	}
	match readiness {
		Readiness::Ready => RingAxis::Ready,
		Readiness::BelowEveryRule if on_chain.closed => RingAxis::Degraded(on_chain.members),
		Readiness::BelowEveryRule | Readiness::DwellPending { .. } => RingAxis::Waiting,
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

/// The selectability of a free entry whose ring has not expired: the first
/// condition that fails, the arriving ones before the held-back ones. `in_ring`
/// is none while its key is in no ring.
fn free_entry_selectability(
	in_ring: Option<&EntryInRing<'_>>,
	now: u64,
	params: &ChainParams,
) -> Selectability {
	let Some(entry) = in_ring else { return Selectability::Arriving(Arriving::Minting) };
	if let Some(arriving) = arriving_in_ring(entry.on_chain, now, params) {
		return Selectability::Arriving(arriving);
	}
	match entry.readiness {
		Readiness::Ready => Selectability::Now,
		Readiness::DwellPending { .. } => Selectability::HeldBack(HeldBack::Dwell),
		Readiness::BelowEveryRule => Selectability::HeldBack(HeldBack::RingBelowThreshold),
	}
}

/// Why an entry in a ring is unavailable whatever the policy says, if it is.
fn arriving_in_ring(entry: &EntryOnChain, now: u64, params: &ChainParams) -> Option<Arriving> {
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

/// Whether the ring of an entry ends so soon that only the rescue sweep unloads
/// it (F2 invariant 1).
pub fn is_left_to_rescue(entry: &EntryOnChain, now: u64, params: &ChainParams) -> bool {
	let margin = params.config().rescue_margin.as_secs();
	entry.expires_at.is_some_and(|expiry| expiry.saturating_sub(margin) <= now)
}

/// Compares the shortest waiting time that a rule of `policy` gives with the
/// time since the entry's key was first seen included in its ring's root.
fn readiness(
	entry: &EntryOnChain,
	included_at: Option<u64>,
	policy: &PrivacyPolicy,
	now: u64,
	params: &ChainParams,
) -> Readiness {
	let EntryOnChain { included, unloaded, .. } = *entry;
	let ring = RingOccupancy { size: params.ring_size(), included, unloaded };
	let shortest_wait = policy
		.values()
		.ready_when
		.iter()
		.filter_map(|rule| rule.waiting_time(&ring))
		.min();
	let Some(wait) = shortest_wait else { return Readiness::BelowEveryRule };
	let ready_at = included_at.map(|at| at.saturating_add(wait.as_secs()));
	if ready_at.is_some_and(|ready_at| ready_at <= now) {
		Readiness::Ready
	} else {
		Readiness::DwellPending { ready_at }
	}
}
