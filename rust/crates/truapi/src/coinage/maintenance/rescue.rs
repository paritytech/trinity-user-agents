//! Which entries the rescue sweep unloads.

use std::collections::BTreeMap;

use super::owning_purse;
use crate::coinage::{
	Asset, ChainParams, PurseId, Snapshot,
	classification::{Arriving, Class, EntryLocal, Selectability, classify},
	ledger::{AssetRecord, total_value},
	operation::OpKind,
	tokens::token_period_number,
	unload_groups::{UnloadGroup, UnloadTarget, divide_into_unloads},
};

/// One unload that moves entries out of a ring that is about to expire.
pub struct DueRescue {
	/// The purse that gets the coins.
	pub purse: PurseId,
	/// The entries and the coins they become.
	pub unload: UnloadGroup,
	/// When the ring expires, in Unix seconds.
	pub ring_expires_at: u64,
}

/// The rescues to start at `now`, the ring that ends first at the beginning. Each
/// is one unload, so that a short supply of tokens holds up only what it cannot
/// pay for.
pub fn find_due_rescues(view: &Snapshot, now: u64, params: &ChainParams) -> Vec<DueRescue> {
	let mut entries: BTreeMap<PurseId, Vec<AssetRecord>> = BTreeMap::new();
	for record in view.all_assets() {
		if needs_rescue(&record.asset, view, now, params) &&
			!was_rescue_tried(&record.asset, view, now, params)
		{
			entries.entry(owning_purse(view, &record.asset)).or_default().push(*record);
		}
	}
	let mut rescues = Vec::new();
	for (purse, entries) in entries {
		let value = total_value(&entries);
		let unloads = divide_into_unloads(&entries, value, UnloadTarget::Coins, view, params);
		rescues.extend(unloads.into_iter().filter_map(|unload| {
			let ring_expires_at = find_ring_expiry(&unload, view)?;
			Some(DueRescue { purse, unload, ring_expires_at })
		}));
	}
	rescues.sort_by_key(|rescue| rescue.ring_expires_at);
	rescues
}

/// Whether nothing holds the entry `asset` and its ring is within the rescue margin
/// of its expiry.
fn needs_rescue(asset: &Asset, view: &Snapshot, now: u64, params: &ChainParams) -> bool {
	let state = classify(asset, view, now, params);
	matches!(state.class, Class::Entry { local: EntryLocal::Available, .. }) &&
		state.selectability == Selectability::Arriving(Arriving::RescueMargin)
}

/// Whether a rescue of the entry `asset` failed in the token period that contains
/// `now`. A rescue ends with its first failed dispatch, which has spent a token. So
/// a rescue that keeps failing uses one token a period.
fn was_rescue_tried(asset: &Asset, view: &Snapshot, now: u64, params: &ChainParams) -> bool {
	let period = token_period_number(now, params);
	view.registrations().consumers(asset).any(|facts| {
		let operation = view.operation(&facts.operation);
		let is_rescue = operation.is_some_and(|operation| operation.kind == OpKind::Rescue);
		let token = facts.picked_token().filter(|token| token.period == period);
		is_rescue && facts.has_failed() && token.is_some()
	})
}

/// Whether some entry has to wait for the next token period, because its rescue failed
/// in this one or no token was left for it. `view` is the state after the rescues of
/// `now` started, and these hold their entries.
pub fn awaits_next_rescue(view: &Snapshot, now: u64, params: &ChainParams) -> bool {
	let mut assets = view.all_assets().map(|record| record.asset);
	assets.any(|asset| needs_rescue(&asset, view, now, params))
}

/// When the ring of the entries of `unload` expires.
fn find_ring_expiry(unload: &UnloadGroup, view: &Snapshot) -> Option<u64> {
	view.entry_in_ring(unload.entries.first()?)?.expires_at
}
