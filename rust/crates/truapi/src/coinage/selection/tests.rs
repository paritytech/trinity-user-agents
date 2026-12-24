
use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		PrivacyPolicy, PrivacyPreset, PrivacyThresholds,
		ledger::{AssetKind, CoinOnChain, CoinRead, EntryOnChain, EntryRead, allocate, observe, snapshot},
		registration::Rows,
		testing::{
			chain_params, facts_at_block_one, observe_allowance, register_with_status, set_status,
			started_store,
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

fn hold(db: &Db, kind: AssetKind, exponent: u8, read: Read) -> Asset {
	let outputs = [Exponent::new(exponent).unwrap()];
	let asset = block_on(db.write(move |tx| allocate(tx, PurseId::MAIN, kind, &outputs))).unwrap()[0];
	let facts = facts_at_block_one(vec![(Subject::Asset(asset), read)]);
	block_on(db.write(move |tx| observe(tx, &facts, NOW - 100, 255))).unwrap();
	asset
}

fn coin(db: &Db, exponent: u8) -> Asset {
	hold(db, AssetKind::Coin, exponent, coin_read(exponent, None))
}

fn coin_read(exponent: u8, locked_until: Option<u64>) -> Read {
	let exponent = Exponent::new(exponent).unwrap();
	Read::Coin(CoinRead::Present(CoinOnChain { exponent, age: 0, locked_until }))
}

fn entry(db: &Db, exponent: u8, ring: u32) -> Asset {
	hold(db, AssetKind::Entry, exponent, Read::Entry(EntryRead::Included(place_in(ring))))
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

fn request(want: Want) -> SelectRequest {
	SelectRequest { purse: PurseId::MAIN, want, forms: Forms::Any, entries_first: false, held_back: false }
}

fn select_on(db: &Db, request: SelectRequest, params: &ChainParams) -> Result<Selection, SelectError> {
	select(&block_on(db.read(snapshot)).unwrap(), request, NOW, params)
}

fn raw(exponents: &[Exponent]) -> Vec<u8> {
	exponents.iter().map(|exponent| exponent.get()).collect()
}

fn allow(db: &Db, allowance: u32) {
	block_on(db.write(move |tx| observe_allowance(tx, allowance))).unwrap();
}

#[test]
fn coins_that_already_sum_are_spent_as_they_are() {
	let db = wallet();
	let four = coin(&db, 2);
	let one = coin(&db, 0);
	coin(&db, 3);
	let selection = select_on(&db, request(Want::Amount(5)), &chain_params()).unwrap();
	assert_eq!(selection.inputs, [four, one]);
	assert_eq!(raw(&selection.outputs), [2, 0]);
	assert!(selection.splits.is_empty());
}

#[test]
fn coins_are_reshaped_by_the_split_plan_when_none_sum() {
	let db = wallet();
	let thirty_two = coin(&db, 5);
	let four = coin(&db, 2);
	let selection = select_on(&db, request(Want::Amount(27)), &chain_params()).unwrap();
	let splits: Vec<(Asset, Vec<u8>)> = selection.splits.iter().map(|(coin, produce)| (*coin, raw(produce))).collect();
	assert_eq!(splits, [(four, vec![0, 0, 1]), (thirty_two, vec![3, 3, 4])]);
	assert_eq!(selection.outputs.iter().map(|e| e.value()).sum::<u64>(), 27);
	assert_eq!(selection.inputs, [four, thirty_two]);
}

#[test]
fn a_spend_for_a_product_takes_entries_first() {
	let db = wallet();
	coin(&db, 4);
	let held = entry(&db, 4, 0);
	let product = SelectRequest { entries_first: true, ..request(Want::Amount(16)) };
	assert_eq!(select_on(&db, product, &chain_params()).unwrap().inputs, [held]);
	let user = select_on(&db, request(Want::Amount(16)), &chain_params()).unwrap();
	assert!(matches!(user.inputs[..], [Asset::Coin { .. }]));
}

#[test]
fn usable_now_comes_before_usable_later() {
	let db = wallet();
	let locked = hold(&db, AssetKind::Coin, 3, coin_read(3, Some(NOW + 60)));
	let free = coin(&db, 3);
	assert_eq!(select_on(&db, request(Want::Amount(8)), &chain_params()).unwrap().inputs, [free]);
	let both = select_on(&db, request(Want::Amount(16)), &chain_params()).unwrap();
	assert_eq!(both.inputs.len(), 2);
	assert!(both.inputs.contains(&locked), "a locked coin is taken when nothing usable now covers it");
}

#[test]
fn selection_fails_only_for_lack_of_value_or_tokens() {
	let db = wallet();
	coin(&db, 1);
	entry(&db, 3, 0);
	assert_eq!(
		select_on(&db, request(Want::Amount(11)), &chain_params()),
		Err(SelectError::InsufficientFunds { available: 10 })
	);
	let only_entries = SelectRequest { forms: Forms::EntriesOnly, ..request(Want::Amount(8)) };
	allow(&db, 0);
	assert_eq!(select_on(&db, only_entries, &chain_params()), Err(SelectError::NoUnloadToken));
	allow(&db, 1);
	assert!(select_on(&db, only_entries, &chain_params()).is_ok());
}

/// Taking a voucher before its time is up gives up some of the privacy it was
/// loaded for. Only the user can decide that, and `held_back` carries the
/// decision.
#[test]
fn a_voucher_that_is_not_ready_is_taken_only_with_held_back_value() {
	let db = started_store(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	block_on(db.write(|tx| observe_allowance(tx, 20))).unwrap();
	let place = EntryOnChain { unloaded: Some(2), ..place_in(0) };
	let waiting = hold(&db, AssetKind::Entry, 3, Read::Entry(EntryRead::Included(place)));

	let unconfirmed = request(Want::Amount(8));
	let refused = Err(SelectError::InsufficientFunds { available: 0 });
	assert_eq!(select_on(&db, unconfirmed, &chain_params()), refused);

	let confirmed = SelectRequest { held_back: true, ..unconfirmed };
	assert_eq!(select_on(&db, confirmed, &chain_params()).unwrap().inputs, [waiting]);
}

/// A received coin is worth spending as soon as a block holds it. Waiting for
/// finality would keep it out of a payment for no reason, because a
/// reorganisation only makes the payment wait.
#[test]
fn a_coin_in_a_best_block_can_be_spent() {
	let db = wallet();
	let received = coin(&db, 3);
	register_with_status(&db, 1, mint_of(received), "PENDING_SUCCESS", None);
	let payment = select_on(&db, request(Want::Amount(8)), &chain_params()).unwrap();
	assert_eq!(payment.inputs, [received]);
}

/// The change of a payment made a second ago does not exist on chain yet, and
/// its transaction can still fail. A payment that took it could stay without
/// an input for good.
#[test]
fn a_coin_still_being_minted_is_not_spent() {
	let db = wallet();
	let change = hold(&db, AssetKind::Coin, 3, Read::Coin(CoinRead::Absent));
	let split = register_with_status(&db, 1, mint_of(change), "PENDING", None);
	let refused = Err(SelectError::InsufficientFunds { available: 0 });
	assert_eq!(select_on(&db, request(Want::Amount(8)), &chain_params()), refused);

	set_status(&db, split, "FINALIZED_SUCCESS", None);
	assert_eq!(select_on(&db, request(Want::Amount(8)), &chain_params()), refused);
}

fn mint_of(output: Asset) -> Rows {
	Rows { outputs: vec![output], ..Rows::default() }
}

#[test]
fn coins_and_entries_together_cover_what_neither_does_alone() {
	let db = wallet();
	let two = coin(&db, 1);
	let eight = entry(&db, 3, 0);
	let selection = select_on(&db, request(Want::Amount(10)), &chain_params()).unwrap();
	assert_eq!(selection.inputs, [two, eight]);
	assert_eq!(selection.outputs.iter().map(|e| e.value()).sum::<u64>(), 10);
}

#[test]
fn a_drain_takes_everything_that_is_not_never() {
	let db = wallet();
	let a = coin(&db, 0);
	let b = entry(&db, 2, 0);
	let selection = select_on(&db, request(Want::Everything), &chain_params()).unwrap();
	assert_eq!(selection.inputs.len(), 2);
	assert!(selection.inputs.contains(&a) && selection.inputs.contains(&b));
	assert_eq!(selection.outputs.iter().map(|e| e.value()).sum::<u64>(), 5);
}

#[test]
fn outputs_sum_to_the_request_on_generated_purses() {
	let mut state = 0x2545_f491_u32;
	let mut next = move || {
		state ^= state << 13;
		state ^= state >> 17;
		state ^= state << 5;
		state
	};
	for _ in 0..12 {
		let db = wallet();
		let mut total = 0;
		for _ in 0..(next() % 6 + 1) {
			let exponent = (next() % 8) as u8;
			total += 1u64 << exponent;
			if next() % 3 == 0 { entry(&db, exponent, next() % 2) } else { coin(&db, exponent) };
		}
		for amount in [1, total / 2, total] {
			let selection = select_on(&db, request(Want::Amount(amount.max(1))), &chain_params());
			if let Ok(selection) = selection {
				assert_eq!(selection.outputs.iter().map(|e| e.value()).sum::<u64>(), amount.max(1));
				let again = select_on(&db, request(Want::Amount(amount.max(1))), &chain_params()).unwrap();
				assert_eq!(selection, again, "selection is deterministic");
			}
		}
	}
}
