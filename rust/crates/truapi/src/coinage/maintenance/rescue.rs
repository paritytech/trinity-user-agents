//! Which entries the rescue sweep unloads.

use std::collections::BTreeMap;

use crate::coinage::{
	Asset, PurseId,
	classification::{
		Arriving, AssetClass, ClassifiedAsset, EntryClass, Selectability, WalletFacts,
		classify_purse,
	},
	ledger::{AssetRecord, total_value},
	operation::OpKind,
	tokens::token_period_number,
	unload_groups::{UnloadGroup, UnloadTarget, divide_into_unloads},
};

/// One unload that takes entries out of a ring that ends soon.
pub struct DueRescue {
	/// The purse that gets the coins.
	pub purse: PurseId,
	/// The entries and the coins they become.
	pub unload: UnloadGroup,
	/// When the ring ends, in Unix seconds.
	pub ring_expires_at: u64,
}

/// The rescues to start now, the ring that ends first at the beginning. Each is one unload,
/// so when there are too few tokens, only those that no token is left for have to wait.
pub fn find_due_rescues(facts: WalletFacts<'_>) -> Vec<DueRescue> {
	let mut entries: BTreeMap<PurseId, Vec<AssetRecord>> = BTreeMap::new();
	for purse in facts.view.purses().map(|purse| purse.id) {
		// The coins of a purse that is being deleted go to the purse that it drains into.
		let into = facts.view.resolve_purse(purse);
		let mut due = find_entries_near_expiry(purse, facts);
		due.retain(|entry| !has_rescue_failed_this_period(&entry.asset, facts));
		entries.entry(into).or_default().extend(due);
	}
	let mut rescues: Vec<DueRescue> = entries
		.into_iter()
		.flat_map(|(purse, entries)| divide_into_rescues(purse, &entries, facts))
		.collect();
	rescues.sort_by_key(|rescue| rescue.ring_expires_at);
	rescues
}

/// Whether some entry has to wait for the next token period, because its rescue failed in this
/// one or no token was left for it. `facts` are the state after the rescues of now have
/// started, which hold their entries.
pub fn awaits_next_rescue(facts: WalletFacts<'_>) -> bool {
	let mut purses = facts.view.purses().map(|purse| purse.id);
	purses.any(|purse| !find_entries_near_expiry(purse, facts).is_empty())
}

/// The entries of `purse` that nothing holds and whose ring ends soon.
fn find_entries_near_expiry(purse: PurseId, facts: WalletFacts<'_>) -> Vec<AssetRecord> {
	let is_near_expiry = |asset: &ClassifiedAsset| {
		*asset.class() == AssetClass::Entry(EntryClass::Available) &&
			asset.selectability() == Selectability::Arriving(Arriving::RescueMargin)
	};
	let assets = classify_purse(facts, purse);
	assets
		.iter()
		.filter(|asset| is_near_expiry(asset))
		.map(|asset| *asset.record())
		.collect()
}

/// Whether a rescue of `entry` failed in the current token period. A rescue ends with its
/// first failed dispatch, which has used a token. So a rescue that keeps failing uses one
/// token a period.
fn has_rescue_failed_this_period(entry: &Asset, facts: WalletFacts<'_>) -> bool {
	let WalletFacts { view, now, params, .. } = facts;
	let period = token_period_number(now, params);
	view.registrations().consumers(entry).any(|record| {
		let operation = view.operation(&record.operation);
		let is_rescue = operation.is_some_and(|operation| operation.kind == OpKind::Rescue);
		let token = record.picked_token().filter(|token| token.period() == period);
		is_rescue && record.has_failed() && token.is_some()
	})
}

/// The unloads that turn all of `entries` into coins of `purse`.
fn divide_into_rescues(
	purse: PurseId,
	entries: &[AssetRecord],
	facts: WalletFacts<'_>,
) -> Vec<DueRescue> {
	let WalletFacts { view, params, .. } = facts;
	let value = total_value(entries);
	let unloads = divide_into_unloads(entries, value, UnloadTarget::Coins, view, params);
	let rescue = |unload: UnloadGroup| {
		let ring_expires_at = view.entry_in_ring(unload.entries.first()?)?.expires_at?;
		Some(DueRescue { purse, unload, ring_expires_at })
	};
	unloads.into_iter().filter_map(rescue).collect()
}
