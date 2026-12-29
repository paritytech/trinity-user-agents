//! Whether the coin that the chain shows at the account of an own coin is that coin.

use crate::coinage::{
	Asset, Snapshot,
	ledger::{CoinOnChain, CoinRead},
	registration::RecordFacts,
};

/// What the chain shows at the account of an own coin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShownCoin<'a> {
	/// No coin.
	Nothing,
	/// Our coin. Its value counts, also when the ledger expects another one. The payer of a
	/// claimed coin can take it away and put a smaller one at the same account before the
	/// claim lands. The claim then moves the smaller one.
	Ours(&'a CoinOnChain),
	/// Not the coin that the ledger expects, while the transaction that creates ours has not
	/// succeeded. Somebody else has put it there.
	Foreign,
	/// A coin of another instance, which our transaction has moved there. The payer had
	/// exchanged the coin for it, so the expected one will never come.
	Worthless,
}

/// Says what `read` shows at the account of `coin`.
pub fn find_shown_coin<'a>(coin: &Asset, read: &'a CoinRead, view: &Snapshot) -> ShownCoin<'a> {
	// A coin that no transaction of this layer creates was found on chain.
	let creator = view.registrations().creator(coin);
	let is_created = creator.is_none_or(RecordFacts::has_succeeded);
	let expected = view.asset(coin).map(|record| record.exponent);
	match read {
		CoinRead::Absent => ShownCoin::Nothing,
		CoinRead::Present(shown) if is_created || expected == Some(shown.exponent) => {
			ShownCoin::Ours(shown)
		},
		CoinRead::OtherInstance if is_created => ShownCoin::Worthless,
		CoinRead::Present(_) | CoinRead::OtherInstance => ShownCoin::Foreign,
	}
}

/// The own coin `coin` as the last read shows it. None when the chain does not show it.
pub fn find_own_coin<'a>(coin: &Asset, view: &'a Snapshot) -> Option<&'a CoinOnChain> {
	let observation = view.coin_observation(coin)?;
	match find_shown_coin(coin, &observation.value, view) {
		ShownCoin::Ours(on_chain) => Some(on_chain),
		ShownCoin::Nothing | ShownCoin::Foreign | ShownCoin::Worthless => None,
	}
}
