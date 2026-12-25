use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		PrivacyPolicy, PrivacyPreset, PrivacyThresholds,
		ledger::{
			AssetKind, CoinOnChain, CoinRead, EntryOnChain, EntryRead, ReadOutcome, Subject,
			allocate, record_observations, snapshot,
		},
		registration::RecordAssets,
		testing::{
			chain_params, entry_in_ring, observe_allowance, reads_at_block_one,
			register_with_status, set_status, started_store,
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

fn hold(db: &Db, kind: AssetKind, exponent: u8, read: ReadOutcome) -> Asset {
	let outputs = [Exponent::new(exponent).unwrap()];
	let asset =
		block_on(db.write(move |tx| allocate(tx, PurseId::MAIN, kind, &outputs))).unwrap()[0];
	let reads = reads_at_block_one(vec![(Subject::Asset(asset), read)]);
	block_on(db.write(move |tx| record_observations(tx, &reads, NOW - 100, 255))).unwrap();
	asset
}

fn coin(db: &Db, exponent: u8) -> Asset {
	hold(db, AssetKind::Coin, exponent, coin_read(exponent, None))
}

fn coin_read(exponent: u8, locked_until: Option<u64>) -> ReadOutcome {
	present_coin(exponent, 0, locked_until)
}

fn present_coin(exponent: u8, age: u32, locked_until: Option<u64>) -> ReadOutcome {
	let exponent = Exponent::new(exponent).unwrap();
	ReadOutcome::Coin(CoinRead::Present(CoinOnChain { exponent, age, locked_until }))
}

fn entry(db: &Db, exponent: u8, ring: u32) -> Asset {
	hold(
		db,
		AssetKind::Entry,
		exponent,
		ReadOutcome::Entry(EntryRead::Included(entry_in_ring(ring))),
	)
}

fn request(want: Want) -> SelectRequest {
	SelectRequest {
		purse: PurseId::MAIN,
		want,
		forms: Forms::Any,
		initiator: Some(Initiator::User),
		held_back: false,
	}
}

fn select_on(
	db: &Db,
	request: SelectRequest,
	params: &ChainParams,
) -> Result<Selection, SelectError> {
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
	let splits: Vec<(Asset, Vec<u8>)> =
		selection.splits.iter().map(|split| (split.coin, raw(&split.produce))).collect();
	assert_eq!(splits, [(four, vec![0, 0, 1]), (thirty_two, vec![3, 3, 4])]);
	assert_eq!(selection.outputs.iter().map(|e| e.value()).sum::<u64>(), 27);
	assert_eq!(selection.inputs, [four, thirty_two]);
}

#[test]
fn a_spend_for_a_product_takes_entries_first() {
	let db = wallet();
	coin(&db, 4);
	let held = entry(&db, 4, 0);
	let product =
		SelectRequest { initiator: Some(Initiator::Product), ..request(Want::Amount(16)) };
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
	assert!(
		both.inputs.contains(&locked),
		"a locked coin is taken when nothing usable now covers it"
	);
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
	assert!(select_on(&db, request(Want::Amount(2)), &chain_params()).is_ok(), "a coin covers it");
	allow(&db, 1);
	assert!(select_on(&db, only_entries, &chain_params()).is_ok());
}

/// Taking a voucher before its time is up gives up some of the privacy it was
/// loaded for. Only the user can decide that, and `held_back` carries the
/// decision.
#[test]
fn an_entry_that_is_not_ready_is_taken_only_with_held_back_value() {
	let db = started_store(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	block_on(db.write(|tx| observe_allowance(tx, 20))).unwrap();
	let entry = EntryOnChain { unloaded: Some(2), ..entry_in_ring(0) };
	let waiting = hold(&db, AssetKind::Entry, 3, ReadOutcome::Entry(EntryRead::Included(entry)));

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
	register_with_status(&db, 1, minting_rows(received), "PENDING_SUCCESS", None);
	let payment = select_on(&db, request(Want::Amount(8)), &chain_params()).unwrap();
	assert_eq!(payment.inputs, [received]);
}

/// The change of a payment made a second ago does not exist on chain yet, and
/// its transaction can still fail. A payment that took it could stay without
/// an input for good.
#[test]
fn a_coin_still_being_minted_is_not_spent() {
	let db = wallet();
	let change = hold(&db, AssetKind::Coin, 3, ReadOutcome::Coin(CoinRead::Absent));
	let split = register_with_status(&db, 1, minting_rows(change), "PENDING", None);
	let refused = Err(SelectError::InsufficientFunds { available: 0 });
	assert_eq!(select_on(&db, request(Want::Amount(8)), &chain_params()), refused);

	set_status(&db, split, "FINALIZED_SUCCESS", None);
	assert_eq!(select_on(&db, request(Want::Amount(8)), &chain_params()), refused);
}

fn minting_rows(output: Asset) -> RecordAssets {
	RecordAssets { outputs: vec![output], ..RecordAssets::default() }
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

/// Every unload uses up one of the day's free tokens, and a coin that gets too
/// old has to be recycled before it can be spent again.
#[test]
fn coins_go_first_and_the_older_one_before_the_newer() {
	let db = wallet();
	let newer = coin(&db, 2);
	let older = hold(&db, AssetKind::Coin, 2, present_coin(2, 5, None));
	let voucher = entry(&db, 4, 0);

	let one_coin = select_on(&db, request(Want::Amount(4)), &chain_params()).unwrap();
	assert_eq!(one_coin.inputs, [older]);

	let voucher_would_do = select_on(&db, request(Want::Amount(16)), &chain_params()).unwrap();
	assert_eq!(voucher_would_do.inputs, [older, newer, voucher]);
	assert_eq!(raw(&voucher_would_do.outputs), [2, 2, 3]);
}

/// The apps have no moves between purses, so the rule that coins go first does
/// not come from them. A move spends coins and vouchers together only when
/// neither covers the amount alone.
#[test]
fn a_move_between_purses_takes_entries_alone_before_it_mixes() {
	let db = wallet();
	coin(&db, 2);
	let voucher = entry(&db, 4, 0);
	let between_purses = SelectRequest { initiator: None, ..request(Want::Amount(16)) };
	assert_eq!(select_on(&db, between_purses, &chain_params()).unwrap().inputs, [voucher]);
}

/// A purse deletion drains again later, so it leaves what cannot be spent yet,
/// such as the change of a payment made a second ago.
#[test]
fn a_drain_takes_every_asset_the_request_may_take() {
	let db = wallet();
	let ready = coin(&db, 0);
	let voucher = entry(&db, 2, 0);
	let locked = hold(&db, AssetKind::Coin, 3, coin_read(3, Some(NOW + 60)));
	let change = hold(&db, AssetKind::Coin, 4, ReadOutcome::Coin(CoinRead::Absent));
	register_with_status(&db, 1, minting_rows(change), "PENDING", None);

	let selection = select_on(&db, request(Want::Everything), &chain_params()).unwrap();

	assert_eq!(selection.inputs, [voucher, ready, locked]);
	assert_eq!(selection.outputs.iter().map(|e| e.value()).sum::<u64>(), 1 + 4 + 8);
}

/// The denomination of $163.84, the largest one.
const LARGEST: u8 = 14;

fn hold_many(count: usize, mut hold_one: impl FnMut() -> Asset) -> Vec<Asset> {
	(0..count).map(|_| hold_one()).collect()
}

/// One unload creates at most 32 coins. 19 vouchers of the largest denomination
/// that pay $2,949.13 leave change of 14 coins, so they need two unloads. With
/// one free token the payment would be refused, although the coins cover it.
#[test]
fn a_product_payment_uses_coins_when_the_change_of_its_unload_needs_another_token() {
	let db = wallet();
	let params = chain_params();
	hold_many(19, || entry(&db, LARGEST, 0));
	let mut coins = hold_many(18, || coin(&db, LARGEST));
	coins.push(coin(&db, 0));
	let amount = 18 * (1 << LARGEST) + 1;
	let payment =
		SelectRequest { initiator: Some(Initiator::Product), ..request(Want::Amount(amount)) };

	allow(&db, 1);
	assert_eq!(select_on(&db, payment, &params).unwrap().inputs, coins);

	allow(&db, 2);
	let unloaded = select_on(&db, payment, &params).unwrap().inputs;
	assert!(unloaded.iter().all(Asset::is_entry), "two tokens are enough: {unloaded:?}");
}

/// The change comes out of the smallest denomination. If it came out of the 19
/// large vouchers, their unload would create more than 32 coins and need a third
/// token.
#[test]
fn the_largest_entries_deliver_first_and_the_smallest_one_gives_the_change() {
	let db = wallet();
	hold_many(19, || entry(&db, LARGEST, 0));
	entry(&db, LARGEST - 1, 0);
	allow(&db, 2);

	let amount = 19 * (1 << LARGEST) + 1;
	let payment = select_on(&db, request(Want::Amount(amount)), &chain_params());

	assert_eq!(payment.map(|payment| payment.inputs.len()), Ok(20));
}

/// The chain pays an external account one amount and creates no coin for it, so
/// the cap on created coins does not add an unload.
#[test]
fn an_external_payment_needs_one_token_for_each_ring_however_large_it_is() {
	let db = wallet();
	hold_many(40, || entry(&db, LARGEST, 0));
	allow(&db, 1);
	let amount = 39 * (1 << LARGEST) + 1;
	let external = SelectRequest { forms: Forms::EntriesOnly, ..request(Want::Amount(amount)) };

	let payment = select_on(&db, external, &chain_params());

	assert_eq!(payment.map(|payment| payment.inputs.len()), Ok(40));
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
			if next() % 3 == 0 {
				entry(&db, exponent, next() % 2)
			} else {
				coin(&db, exponent)
			};
		}
		for amount in [1, total / 2, total] {
			let selection = select_on(&db, request(Want::Amount(amount.max(1))), &chain_params())
				.expect("the purse covers the amount, and 20 tokens are free");
			assert_eq!(selection.outputs.iter().map(|e| e.value()).sum::<u64>(), amount.max(1));
			let again =
				select_on(&db, request(Want::Amount(amount.max(1))), &chain_params()).unwrap();
			assert_eq!(selection, again, "selection is deterministic");
		}
	}
}
