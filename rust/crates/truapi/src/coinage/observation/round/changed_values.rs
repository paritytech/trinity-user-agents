//! Which own coins have another value on chain than in the ledger.

use super::AssetReads;
use crate::coinage::{
	Asset, Exponent, Snapshot,
	classification::{ShownCoin, classify_shown_coin},
	registration::RecordFacts,
};

/// The own coins whose value in the ledger is wrong, with the value that `reads` show.
///
/// A coin that somebody else has put at our account changes nothing. The oracle would
/// otherwise take it for the coin of our transaction, and a transaction that never landed
/// would count as done.
pub fn find_changed_values(view: &Snapshot, reads: &AssetReads) -> Vec<(Asset, Exponent)> {
	let coins = reads.shown_coins().filter(|(coin, _)| is_ours_alone(coin, view));
	coins
		.filter_map(|(coin, read)| match classify_shown_coin(coin, read, view) {
			ShownCoin::OtherValue(shown) => Some((*coin, shown.exponent)),
			ShownCoin::Nothing |
			ShownCoin::Expected(_) |
			ShownCoin::Foreign |
			ShownCoin::Worthless => None,
		})
		.collect()
}

/// Whether `coin` is an own coin that nobody else can have moved and no transaction of ours
/// holds.
///
/// The payee of a handed-out coin can take it and send another one to the same account. After
/// our own transaction has spent a coin, a stranger can do that too. The ledger has to keep the
/// value that was handed out or spent.
fn is_ours_alone(coin: &Asset, view: &Snapshot) -> bool {
	let mut consumers = view.registrations().consumers(coin);
	view.asset(coin).is_some() &&
		view.disclosure(coin).is_none() &&
		consumers.all(RecordFacts::has_failed)
}
