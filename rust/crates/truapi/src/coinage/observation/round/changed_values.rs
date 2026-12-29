//! Which own coins have another value on chain than in the ledger.

use std::collections::HashMap;

use crate::coinage::{
	Asset, Exponent, Snapshot,
	classification::{ShownCoin, find_shown_coin},
	ledger::CoinRead,
};

/// The own coins whose value in the ledger is wrong, with the value that `reads` show.
///
/// A coin that somebody else has put at our account changes nothing. The oracle would
/// otherwise take it for the coin of our transaction, and a transaction that never landed
/// would count as done.
pub fn find_changed_values(
	view: &Snapshot,
	reads: &HashMap<Asset, CoinRead>,
) -> Vec<(Asset, Exponent)> {
	let changed_value = |(coin, read): (&Asset, &CoinRead)| {
		// The ledger holds no value of a peer's coin.
		let expected = view.asset(coin)?.exponent;
		let ShownCoin::Ours(shown) = find_shown_coin(coin, read, view) else { return None };
		(shown.exponent != expected).then_some((*coin, shown.exponent))
	};
	reads.iter().filter_map(changed_value).collect()
}
