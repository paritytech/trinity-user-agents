
use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		PrivacyPolicy,
		ledger::{AssetKind, CoinOnChain, EntryOnChain, allocate, create_purse, observe, snapshot},
		operation::OpKey,
		registration::{Admission, Rows},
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

fn holding(db: &Db, purse: PurseId, kind: AssetKind, exponent: u8, read: Read) -> Asset {
	let outputs = [Exponent::new(exponent).unwrap()];
	let asset = block_on(db.write(move |tx| allocate(tx, purse, kind, &outputs))).unwrap()[0];
	observe_asset(db, asset, read);
	asset
}

fn observe_asset(db: &Db, asset: Asset, read: Read) {
	let facts = facts_at_block_one(vec![(Subject::Asset(asset), read)]);
	block_on(db.write(move |tx| observe(tx, &facts, NOW - 100, 255))).unwrap();
}

fn coin(exponent: u8, age: u32, locked_until: Option<u64>) -> Read {
	let exponent = Exponent::new(exponent).unwrap();
	Read::Coin(CoinRead::Present(CoinOnChain { exponent, age, locked_until }))
}

fn entry(ring: u32) -> Read {
	Read::Entry(EntryRead::Included(place_in(ring)))
}

fn unloaded_entry(ring: u32) -> Read {
	Read::Entry(EntryRead::Unloaded(place_in(ring)))
}

fn place_in(ring: u32) -> EntryOnChain {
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

fn balance_with_allowance(db: &Db, purse: PurseId, allowance: u32) -> Balance {
	block_on(db.write(move |tx| observe_allowance(tx, allowance))).unwrap();
	balance(&block_on(db.read(snapshot)).unwrap(), purse, NOW, &chain_params())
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

#[test]
fn an_entry_is_spendable_only_while_a_token_can_unload_it() {
	let db = wallet();
	holding(&db, PurseId::MAIN, AssetKind::Entry, 4, entry(0));
	holding(&db, PurseId::MAIN, AssetKind::Entry, 4, entry(0));
	holding(&db, PurseId::MAIN, AssetKind::Entry, 2, entry(5));
	let both = balance_with_allowance(&db, PurseId::MAIN, 2);
	assert_eq!(both, Balance { spendable: 36, held_back: 0, arriving: 0 }, "one token per ring");
	let one = balance_with_allowance(&db, PurseId::MAIN, 1);
	assert_eq!(one, Balance { spendable: 32, held_back: 0, arriving: 4 }, "the larger group gets the token");
	let none = balance_with_allowance(&db, PurseId::MAIN, 0);
	assert_eq!(none, Balance { spendable: 0, held_back: 0, arriving: 36 });
}

#[test]
fn the_main_purse_takes_tokens_before_product_purses() {
	let db = wallet();
	let product = block_on(db.write(|tx| create_purse(tx, "p".into(), Vec::new(), 0))).unwrap();
	holding(&db, product, AssetKind::Entry, 6, entry(0));
	holding(&db, PurseId::MAIN, AssetKind::Entry, 1, entry(3));
	assert_eq!(balance_with_allowance(&db, PurseId::MAIN, 1).spendable, 2);
	assert_eq!(balance_with_allowance(&db, product, 1), Balance { spendable: 0, held_back: 0, arriving: 64 });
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
	let split = Rows { outputs: vec![change], ..Rows::default() };
	let split = register_with_status(&db, 1, split, "PENDING_SUCCESS", None);
	observe_asset(&db, change, Read::Coin(CoinRead::Absent));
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
	holding(&db, PurseId::MAIN, AssetKind::Coin, 3, Read::Coin(CoinRead::Absent));
	holding(&db, PurseId::MAIN, AssetKind::Entry, 4, Read::Entry(EntryRead::Absent));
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

fn entry_unloaded(ring: u32, unloaded: Option<u32>) -> Read {
	Read::Entry(EntryRead::Included(EntryOnChain { unloaded, ..place_in(ring) }))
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
	let rows = Rows { inputs: vec![left], outputs: vec![unloaded] };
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
