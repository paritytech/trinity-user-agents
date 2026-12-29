use std::collections::HashMap;

use super::*;
use crate::{
	coinage::{
		Exponent,
		ledger::{CoinOnChain, CoinRead, EntryOnChain, EntryRead},
		observation::tests::Bench,
		testing::{NOW, chain_params, entry_in_ring, present_coin, set_status},
	},
	durable::DurableTxId,
};

/// The durability layer asks about a waiting transaction only every 30 seconds, so each
/// block names the inputs that arrived.
#[test]
fn an_input_that_arrived_wakes_its_waiting_transaction() {
	let bench = Bench::new();
	let (claims, coins): (Vec<DurableTxId>, Vec<Asset>) = (1..=5)
		.map(|id| bench.claim(id))
		.map(|(claim, coin, _)| (claim, Asset::PeerCoin(coin.account())))
		.unzip();
	set_status(&bench.wallet.db, claims[4], "PENDING", None);
	let locked =
		CoinOnChain { exponent: Exponent::new(2).unwrap(), age: 0, locked_until: Some(NOW + 60) };
	let shown = HashMap::from([
		(coins[0], Ok(present_coin(2, 0, None))),
		(coins[1], Ok(CoinRead::Absent)),
		(coins[2], Ok(CoinRead::OtherInstance)),
		(coins[3], Ok(CoinRead::Present(locked))),
		(coins[4], Ok(present_coin(2, 0, None))),
	]);
	let reads = AssetReads { coins: shown, entries: HashMap::new() };

	let arrived = find_inputs_worth_waking(&bench.wallet.view(), &reads, NOW, &chain_params());

	assert_eq!(arrived, [coins[0], coins[2]]);
}

/// An unload waits for the entry that cannot be spent yet. A block that shows it wakes the
/// unload, also while its other entries were there all the time.
#[test]
fn an_entry_whose_ring_root_includes_it_now_wakes_its_unload() {
	let bench = Bench::new();
	let entries = [(); 2].map(|()| bench.wallet.add_entry(4, 0));
	bench.register(1, &entries, &[]);
	let arrived_with = |second: EntryRead| {
		let shown =
			[(entries[0], Ok(EntryRead::Included(entry_in_ring(0)))), (entries[1], Ok(second))];
		let reads = AssetReads { coins: HashMap::new(), entries: HashMap::from(shown) };
		find_inputs_worth_waking(&bench.wallet.view(), &reads, NOW, &chain_params())
	};

	let not_in_root = EntryOnChain { included: 0, ..entry_in_ring(0) };
	assert_eq!(arrived_with(EntryRead::Included(not_in_root)), [entries[0]]);
	assert_eq!(arrived_with(EntryRead::Included(entry_in_ring(0))), entries);
	let in_other_ring = EntryRead::Included(entry_in_ring(1));
	assert_eq!(arrived_with(in_other_ring), [entries[0]], "they can never be unloaded together");
}
