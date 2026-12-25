
use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		PrivacyPolicy,
		ledger::{
			AssetKind, CoinOnChain, CoinRead, EntryOnChain, EntryRead, ReadOutcome, Subject, allocate,
			record_observations, snapshot,
		},
		operation::OpKey,
		registration::{Admission, RecordAssets},
		testing::{
			chain_params, facts_at_block_one, observe_allowance, register_rows,
			register_with_status, set_status,
			started_store, unbuilt_engine,
		},
	},
	store::Db,
};

const NOW: u64 = 1_000_000;

fn wallet() -> Db {
	let db = started_store(PrivacyPolicy::fastest());
	block_on(db.write(|tx| observe_allowance(tx, 20))).unwrap();
	db
}

fn holding(db: &Db, purse: PurseId, kind: AssetKind, exponent: u8, read: ReadOutcome) -> Asset {
	let outputs = [Exponent::new(exponent).unwrap()];
	let asset = block_on(db.write(move |tx| allocate(tx, purse, kind, &outputs))).unwrap()[0];
	observe_asset(db, asset, read);
	asset
}

fn observe_asset(db: &Db, asset: Asset, read: ReadOutcome) {
	let facts = facts_at_block_one(vec![(Subject::Asset(asset), read)]);
	block_on(db.write(move |tx| record_observations(tx, &facts, NOW - 100, 255))).unwrap();
}

fn coin(exponent: u8, age: u32, locked_until: Option<u64>) -> ReadOutcome {
	let exponent = Exponent::new(exponent).unwrap();
	ReadOutcome::Coin(CoinRead::Present(CoinOnChain { exponent, age, locked_until }))
}

fn entry(ring: u32) -> ReadOutcome {
	ReadOutcome::Entry(EntryRead::Included(place_in_ring(ring)))
}

fn unloaded_entry(ring: u32) -> ReadOutcome {
	ReadOutcome::Entry(EntryRead::Unloaded(place_in_ring(ring)))
}

fn place_in_ring(ring: u32) -> EntryOnChain {
	EntryOnChain {
		ring,
		revision: 1,
		page: 0,
		position: 0,
		members: 10,
		included: 10,
		closed: false,
		expires_at: None,
		locked_until: None,
		unloaded: None,
	}
}

#[test]
fn every_holding_falls_in_exactly_one_bucket() {
	let db = wallet();
	holding(&db, PurseId::MAIN, AssetKind::Coin, 3, coin(3, 0, None));
	holding(&db, PurseId::MAIN, AssetKind::Coin, 2, coin(2, 0, Some(NOW + 60)));
	holding(&db, PurseId::MAIN, AssetKind::Coin, 1, coin(1, 14, None));
	let view = block_on(db.read(snapshot)).unwrap();
	let balance = balance(&view, PurseId::MAIN, NOW, &chain_params());
	assert_eq!(balance, Balance { spendable: 8, held_back: 0, arriving: 4 + 2 });
}

/// The day's free tokens can be used up while the money is still there. A card
/// that then showed less would tell the user that money is gone, so the payment
/// that needs a token is refused instead.
#[test]
fn a_ready_voucher_counts_as_spendable_without_a_free_token() {
	let db = wallet();
	block_on(db.write(|tx| observe_allowance(tx, 0))).unwrap();
	holding(&db, PurseId::MAIN, AssetKind::Entry, 4, entry(0));
	let spendable = Balance { spendable: 16, ..Balance::default() };
	assert_eq!(balance_of_main(&db), spendable);
}

fn balance_of_main(db: &Db) -> Balance {
	balance(&block_on(db.read(snapshot)).unwrap(), PurseId::MAIN, NOW, &chain_params())
}

/// The same seed runs on two devices, and the other one spent the coin. No
/// record here says so. As soon as the coin's own creation is final, its
/// absence can only mean that it is spent.
#[test]
fn a_coin_another_device_spent_leaves_the_balance() {
	let db = wallet();
	let change = holding(&db, PurseId::MAIN, AssetKind::Coin, 3, coin(3, 0, None));
	let split = RecordAssets { outputs: vec![change], ..RecordAssets::default() };
	let split = register_with_status(&db, 1, split, "PENDING_SUCCESS", None);
	observe_asset(&db, change, ReadOutcome::Coin(CoinRead::Absent));
	let arriving = Balance { arriving: 8, ..Balance::default() };
	assert_eq!(balance_of_main(&db), arriving, "a reorganisation can have dropped the split");

	set_status(&db, split, "FINALIZED_SUCCESS", None);
	assert_eq!(balance_of_main(&db), Balance::default());

	observe_asset(&db, change, coin(3, 0, None));
	let spendable = Balance { spendable: 8, ..Balance::default() };
	assert_eq!(balance_of_main(&db), spendable, "a reorganisation brings the coin back");
}

#[test]
fn a_voucher_unloaded_elsewhere_counts_nowhere() {
	let db = wallet();
	let voucher = holding(&db, PurseId::MAIN, AssetKind::Entry, 4, entry(0));
	assert_eq!(balance_of_main(&db).spendable, 16);
	observe_asset(&db, voucher, unloaded_entry(0));
	assert_eq!(balance_of_main(&db), Balance::default());
}

/// A crash of the old app could leave a coin in its tables that no transaction
/// creates and that never reached the chain. The import copies the row as it
/// is.
#[test]
fn an_imported_coin_that_is_not_on_chain_counts_nowhere() {
	let db = wallet();
	holding(&db, PurseId::MAIN, AssetKind::Coin, 3, ReadOutcome::Coin(CoinRead::Absent));
	holding(&db, PurseId::MAIN, AssetKind::Entry, 4, ReadOutcome::Entry(EntryRead::Absent));
	assert_eq!(balance_of_main(&db), Balance::default());
}

/// The score both shipped wallets draw for a ring.
#[test]
fn fungibility_is_the_share_of_a_ring_that_unloads_have_not_spent() {
	let scores = [
		fungibility(10, 10, 0),
		fungibility(10, 10, 5),
		fungibility(10, 5, 0),
		fungibility(10, 5, 9),
		fungibility(0, 5, 0),
		fungibility(10, 0, 0),
	];
	assert_eq!(scores, [100, 75, 50, 0, 0, 0]);
}

fn entry_unloaded(ring: u32, unloaded: Option<u32>) -> ReadOutcome {
	ReadOutcome::Entry(EntryRead::Included(EntryOnChain { unloaded, ..place_in_ring(ring) }))
}

/// A wallet card draws a row per counted coin and entry next to the balance,
/// so both come from one snapshot, and a coin this wallet unloaded carries
/// the ring it left.
#[test]
fn holdings_carry_a_row_per_counted_holding_with_what_the_card_draws() {
	let db = wallet();
	let params = chain_params();
	let spare = holding(&db, PurseId::MAIN, AssetKind::Coin, 3, coin(3, 2, None));
	let locked = holding(&db, PurseId::MAIN, AssetKind::Coin, 2, coin(2, 0, Some(NOW + 60)));
	let unknown = holding(&db, PurseId::MAIN, AssetKind::Entry, 4, entry_unloaded(1, None));
	let left = holding(&db, PurseId::MAIN, AssetKind::Entry, 5, entry_unloaded(0, Some(5)));
	let unloaded = holding(&db, PurseId::MAIN, AssetKind::Coin, 5, coin(5, 1, None));
	let engine = unbuilt_engine(db.clone());
	let rows = RecordAssets { inputs: vec![left], outputs: vec![unloaded] };
	let unload = register_rows(&engine, &OpKey::own([1; 32]), Admission::Ordinary, vec![rows]).unwrap()[0];
	set_status(&db, unload, "FINALIZED_SUCCESS", None);

	let view = block_on(db.read(snapshot)).unwrap();
	let row = |asset, exponent, ready, age, batch_unloaded, fungibility| Holding {
		asset,
		exponent: Exponent::new(exponent).unwrap(),
		ready,
		age,
		batch_unloaded,
		fungibility,
	};
	let ring_left = Some(fungibility(params.ring_size(), 10, 5));
	assert_eq!(
		holdings(&view, PurseId::MAIN, NOW, &params),
		Holdings {
			balance: balance(&view, PurseId::MAIN, NOW, &params),
			rows: vec![
				row(spare, 3, true, Some(2), false, None),
				row(locked, 2, false, Some(0), false, None),
				row(unloaded, 5, true, Some(1), true, ring_left),
				row(unknown, 4, true, None, false, None),
			],
		}
	);
}

mod use_cases;
