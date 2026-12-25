//! Scenarios with several transactions in a row.

use super::*;

/// The card of a coin shows how well it hides its owner. A payment splits a
/// coin, and the change hides exactly as well as the coin did. The chain says
/// nothing about it, so the change would show an unknown quality.
#[test]
fn change_keeps_the_quality_of_its_coin() {
	let db = wallet();
	let half_unloaded = EntryOnChain { unloaded: Some(5), ..place_in_ring(0) };
	let voucher = ReadOutcome::Entry(EntryRead::Unloaded(half_unloaded));
	let voucher = holding(&db, PurseId::MAIN, AssetKind::Entry, 5, voucher);
	let unloaded =
		holding(&db, PurseId::MAIN, AssetKind::Coin, 5, ReadOutcome::Coin(CoinRead::Absent));
	let change = holding(&db, PurseId::MAIN, AssetKind::Coin, 4, coin(4, 1, None));
	let unload = RecordAssets { inputs: vec![voucher], outputs: vec![unloaded] };
	register_with_status(&db, 1, unload, "FINALIZED_SUCCESS", None);
	let split = RecordAssets { inputs: vec![unloaded], outputs: vec![change] };
	register_with_status(&db, 2, split, "FINALIZED_SUCCESS", None);

	let params = chain_params();
	let view = block_on(db.read(snapshot)).unwrap();
	let expected = Holding {
		asset: change,
		exponent: Exponent::new(4).unwrap(),
		ready: true,
		age: Some(1),
		batch_unloaded: false,
		fungibility: Some(fungibility(params.ring_size(), 10, 5)),
	};
	assert_eq!(holdings(&view, PurseId::MAIN, NOW, &params).rows, [expected]);
}
