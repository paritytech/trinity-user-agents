//! Which coins the recycling sweep turns into entries.

use core::cmp::Reverse;

use crate::coinage::{
	Asset, ChainParams, PurseId, Snapshot,
	classification::{
		Arriving, Class, CoinClass, Selectability, classify, coins_due_for_recycling,
	},
};

/// One coin that the recycling sweep turns into an entry.
pub struct DueRecycling {
	/// The purse that gets the entry.
	pub purse: PurseId,
	/// The coin.
	pub coin: Asset,
}

/// The recyclings to start at `now`, the oldest coin first. They take the coins that
/// the policy recycles, and every available coin at the age cutoff, which is exempt
/// from the policy's cap and from the token reserve (invariant 6).
pub fn find_due_recyclings(view: &Snapshot, now: u64, params: &ChainParams) -> Vec<DueRecycling> {
	let mut recyclings = Vec::new();
	for purse in view.purses().map(|purse| purse.id) {
		let due = coins_due_for_recycling(view, purse, now, params);
		let coins = view.assets(purse).map(|record| record.asset);
		let taken = coins
			.filter(|coin| due.contains(coin) || is_at_age_cutoff(coin, view, now, params))
			.map(|coin| DueRecycling { purse, coin });
		recyclings.extend(taken);
	}
	let age = |coin: &Asset| view.coin_on_chain(coin).map_or(0, |coin| coin.age);
	recyclings.sort_by_key(|recycling| (Reverse(age(&recycling.coin)), recycling.coin));
	recyclings
}

fn is_at_age_cutoff(coin: &Asset, view: &Snapshot, now: u64, params: &ChainParams) -> bool {
	let state = classify(coin, view, now, params);
	state.class == Class::Coin(CoinClass::Available) &&
		state.selectability == Selectability::Arriving(Arriving::AgeCutoff)
}
