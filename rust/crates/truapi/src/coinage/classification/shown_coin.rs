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
	/// The coin that the ledger expects.
	Expected(&'a CoinOnChain),
	/// Our coin, but with another value than the ledger has for it. The payer of a claimed coin
	/// can take it away and put a smaller one at the same account before the claim lands. The
	/// claim then moves the smaller one.
	///
	/// The next observation corrects the ledger, unless the coin was handed out or a
	/// transaction of ours holds it. Until then nothing may spend the coin, because it would be
	/// spent with the wrong value.
	OtherValue(&'a CoinOnChain),
	/// Not the coin that the ledger expects, while the transaction that creates ours has no
	/// final success. Somebody else can have put it there.
	Foreign,
	/// A coin of another instance, which our transaction has moved there. The payer had
	/// exchanged the coin for it, so the expected one will never come.
	Worthless,
}

/// Says what `read` shows at the account of the own coin `coin`.
pub fn classify_shown_coin<'a>(coin: &Asset, read: &'a CoinRead, view: &Snapshot) -> ShownCoin<'a> {
	let expected = view.asset(coin).map(|record| record.exponent);
	// A coin that no transaction of this layer creates was found on chain, so it is created.
	let creator = view.registrations().creator(coin);
	let is_created = creator.is_none_or(RecordFacts::has_succeeded);
	let is_finally_created = creator.is_none_or(RecordFacts::has_finally_succeeded);
	match read {
		CoinRead::Absent => ShownCoin::Nothing,
		CoinRead::Present(shown) if expected == Some(shown.exponent) => ShownCoin::Expected(shown),
		// The ledger takes over this value. A reorganisation can still take back a success in a
		// best block, so that is not enough.
		CoinRead::Present(shown) if is_finally_created => ShownCoin::OtherValue(shown),
		// This changes no value in the ledger, so a success in a best block is enough. The next
		// read decides again after a reorganisation.
		CoinRead::OtherInstance if is_created => ShownCoin::Worthless,
		CoinRead::Present(_) | CoinRead::OtherInstance => ShownCoin::Foreign,
	}
}

/// The own coin `coin` as the last read shows it. None when the chain does not show it, or
/// shows another coin than the ledger expects.
pub fn find_expected_coin<'a>(coin: &Asset, view: &'a Snapshot) -> Option<&'a CoinOnChain> {
	let observation = view.coin_observation(coin)?;
	match classify_shown_coin(coin, &observation.value, view) {
		ShownCoin::Expected(on_chain) => Some(on_chain),
		ShownCoin::Nothing |
		ShownCoin::OtherValue(_) |
		ShownCoin::Foreign |
		ShownCoin::Worthless => None,
	}
}
