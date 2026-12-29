//! Which own coins have another value on chain than in the ledger.

use std::collections::HashMap;

use crate::coinage::{Asset, Exponent, Snapshot, ledger::CoinRead, registration::RecordFacts};

/// The own coins whose value in the ledger is wrong, with the value that `reads` show.
///
/// The ledger gets the value of a claimed coin before the claim is sent. Until the claim
/// lands, the payer can take that coin away and put a smaller one at the same account. Our
/// claim then moves the smaller one, and the chain is right.
///
/// The value is changed only after the transaction that creates the coin has succeeded.
/// Before that, somebody else could have put a coin at our account. The oracle would then
/// take it for the coin of the transaction, and a claim that never landed would count.
pub fn find_changed_values(
	view: &Snapshot,
	reads: &HashMap<Asset, CoinRead>,
) -> Vec<(Asset, Exponent)> {
	let registrations = view.registrations();
	let changed_value = |(coin, read): (&Asset, &CoinRead)| {
		let shown = read.coin_on_chain()?.exponent;
		let is_other_value = view.asset(coin)?.exponent != shown;
		let is_created = registrations.creator(coin).is_some_and(RecordFacts::has_succeeded);
		(is_other_value && is_created).then_some((*coin, shown))
	};
	reads.iter().filter_map(changed_value).collect()
}
