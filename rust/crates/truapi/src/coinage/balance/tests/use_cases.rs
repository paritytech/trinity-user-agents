//! Scenarios with several transactions in a row.

use super::*;

/// The card of a coin shows how well it hides its owner. A payment splits a
/// coin, and the change hides exactly as well as the coin did. The chain says
/// nothing about it, so the change would show an unknown quality.
#[test]
fn change_keeps_the_quality_of_its_coin() {
	let db = wallet();
	let half_unloaded = EntryOnChain { unloaded: Some(5), ..entry_in_ring(0) };
	let voucher = EntryRead::Unloaded(half_unloaded);
	let voucher = hold_entry(&db, 5, voucher, NOW - 100);
	let unloaded = hold_coin(&db, 5, CoinRead::Absent, NOW - 100);
	let change = hold_coin(&db, 4, present_coin(4, 1, None), NOW - 100);
	let unload = RecordAssets { inputs: vec![voucher], outputs: vec![unloaded] };
	register_with_status(&db, 1, unload, "FINALIZED_SUCCESS", None);
	let split = RecordAssets { inputs: vec![unloaded], outputs: vec![change] };
	register_with_status(&db, 2, split, "FINALIZED_SUCCESS", None);

	let expected = Holding {
		asset: change,
		exponent: Exponent::new(4).unwrap(),
		ready: true,
		age: Some(1),
		batch_unloaded: false,
		fungibility: Some(fungibility(chain_params().ring_size(), 10, 5)),
	};
	assert_eq!(holdings_of_main(&db).rows, [expected]);
}
