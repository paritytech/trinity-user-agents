//! Which coins the recycling sweep turns into entries.

use core::cmp::Reverse;
use std::collections::HashSet;

use crate::coinage::{
	Asset, PurseId,
	classification::{
		Arriving, ClassifiedAsset, Selectability, WalletFacts, classify_purse,
		coins_due_for_recycling,
	},
};

/// One coin that the recycling sweep turns into an entry.
pub struct DueRecycling {
	/// The purse that gets the entry.
	pub purse: PurseId,
	/// The coin.
	pub coin: Asset,
	/// Its age.
	age: u32,
}

/// The recyclings to start now, the oldest coin first.
///
/// They take every available coin at the age cutoff, because nobody can spend such a coin any
/// more. The coins that the policy recycles are taken only while the number of free tokens is
/// known and high enough. An entry cannot be spent without a token, and a user in no personhood
/// ring gets none.
pub fn find_due_recyclings(facts: WalletFacts<'_>) -> Vec<DueRecycling> {
	let purses = facts.view.purses().map(|purse| purse.id);
	let mut recyclings: Vec<DueRecycling> =
		purses.flat_map(|purse| find_due_recyclings_of_purse(purse, facts)).collect();
	recyclings.sort_by_key(|recycling| (Reverse(recycling.age), recycling.coin));
	recyclings
}

fn find_due_recyclings_of_purse(purse: PurseId, facts: WalletFacts<'_>) -> Vec<DueRecycling> {
	let assets = classify_purse(facts, purse);
	let at_age_cutoff = assets.iter().filter(|asset| is_at_age_cutoff(asset));
	let mut coins: HashSet<Asset> = at_age_cutoff.map(|asset| asset.record().asset).collect();
	if facts.quota.is_some() {
		coins.extend(coins_due_for_recycling(facts, purse));
	}
	// Both kinds are chosen by their age, so the chain has shown it for each of them.
	let recycling =
		|coin: Asset| Some(DueRecycling { purse, coin, age: facts.view.coin_on_chain(&coin)?.age });
	coins.into_iter().filter_map(recycling).collect()
}

fn is_at_age_cutoff(asset: &ClassifiedAsset) -> bool {
	asset.selectability() == Selectability::Arriving(Arriving::AgeCutoff)
}
