use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		Exponent, PrivacyPolicy, PurseId,
		ledger::{AssetKind, allocate, record_observations, snapshot},
		operation::{OpKey, Retry},
		record_params::{Call, RecordParams, UnloadToken},
		registration::{Admission, RecordAssets},
		testing::{
			chain_params, observe_allowance, reads_at_block_one, register_records,
			register_with_status, set_status, started_store, unbuilt_engine,
		},
	},
	runtime::personhood::PersonhoodCollection,
	store::Db,
};

/// A time in period 3 of the fixture's one-day periods.
const NOW: u64 = 3 * 86_400 + 100;

fn ledger() -> Db {
	let db = started_store(PrivacyPolicy::fastest());
	block_on(db.write(|tx| observe_allowance(tx, 20))).unwrap();
	db
}

fn token(slot: u32) -> TokenId {
	TokenId { collection: PersonhoodCollection::People, period: 3, slot }
}

fn present(db: &Db, id: u8, slot: u32) -> crate::durable::DurableTxId {
	let engine = unbuilt_engine(db.clone());
	let operation = OpKey { scope: b"p".to_vec(), id: [id; 32] };
	let picked = UnloadToken::Picked(token(slot));
	let unload = RecordParams { call: Call::UnloadToCoins, retry: Retry::Never, token: picked };
	let records = vec![(RecordAssets::default(), unload.to_params())];
	register_records(&engine, &operation, Admission::Ordinary, records).unwrap()[0]
}

fn view(db: &Db) -> Snapshot {
	block_on(db.read(snapshot)).unwrap()
}

#[test]
fn a_token_state_follows_the_records_that_present_it() {
	let db = ledger();
	assert_eq!(token_state(token(0), &view(&db)), TokenState::NotApplied);
	let record = present(&db, 1, 0);
	let state = |status, failure| {
		set_status(&db, record, status, failure);
		token_state(token(0), &view(&db))
	};
	assert_eq!(state("PENDING_SUBMISSION", None), TokenState::NotApplied);
	assert_eq!(state("PENDING", None), TokenState::Unknown);
	assert_eq!(state("FAILURE", Some("EXPIRED")), TokenState::NotApplied);
	assert_eq!(state("FAILURE", Some("REJECTED")), TokenState::NotApplied);
	assert_eq!(state("FAILURE", Some("ABANDONED")), TokenState::NotApplied);
	assert_eq!(state("FAILURE", Some("DISPATCH_FAILED")), TokenState::Applied);
	assert_eq!(state("FINALIZED_SUCCESS", None), TokenState::Applied);
}

#[test]
fn a_token_the_chain_shows_consumed_is_applied() {
	let db = ledger();
	observe_token(&db, token(2), true);
	assert_eq!(token_state(token(2), &view(&db)), TokenState::Applied);
}

fn tokens_for_new_send(db: &Db) -> u32 {
	count_tokens_for_new_operation(NOW, &view(db), &chain_params())
}

/// The first send was accepted because a token was free for it. Until its
/// unload is built, no record names that token, so only the count protects it
/// from a second send.
#[test]
fn a_waiting_unload_holds_a_token() {
	let db = ledger();
	let outputs = [Exponent::new(4).unwrap()];
	let voucher =
		block_on(db.write(move |tx| allocate(tx, PurseId::MAIN, AssetKind::Entry, &outputs)))
			.unwrap()[0];
	let unload = RecordAssets { inputs: vec![voucher], ..RecordAssets::default() };
	assert_eq!(tokens_for_new_send(&db), 20);

	let record = register_with_status(&db, 1, unload, "PENDING_SUBMISSION", None);
	assert_eq!(tokens_for_new_send(&db), 19);

	set_status(&db, record, "FAILURE", Some("ABANDONED"));
	assert_eq!(tokens_for_new_send(&db), 20);
}

/// Each collection has its own tokens. When the new collection's token of the
/// same slot reads as unused, that says nothing about the old one, and an
/// unload that presented the old one again would be refused on chain.
#[test]
fn a_token_stays_used_after_the_upgrade_to_people() {
	let db = ledger();
	let as_lite_person = TokenId { collection: PersonhoodCollection::LitePeople, ..token(0) };
	observe_token(&db, as_lite_person, true);
	observe_token(&db, token(0), false);
	assert_eq!(token_state(as_lite_person, &view(&db)), TokenState::Applied);
	assert_eq!(token_state(token(0), &view(&db)), TokenState::NotApplied);
	assert_eq!(tokens_for_new_send(&db), 20);
}

fn observe_token(db: &Db, token: TokenId, consumed: bool) {
	let reads = reads_at_block_one(vec![(Subject::Token(token), ReadOutcome::Token { consumed })]);
	block_on(db.write(move |tx| record_observations(tx, &reads, NOW, 255))).unwrap();
}

#[test]
fn the_supply_counts_the_slots_no_attempt_took() {
	let db = ledger();
	let submitted = present(&db, 1, 0);
	set_status(&db, submitted, "PENDING", None);
	let used = present(&db, 2, 2);
	set_status(&db, used, "FINALIZED_SUCCESS", None);
	let supply = supply(NOW, &view(&db), &chain_params());
	assert_eq!(supply.period, 3);
	assert_eq!(supply.reserve, 4);
	assert_eq!(supply.free_count(), 18);
}

#[test]
fn the_supply_runs_low_at_the_reserve() {
	let db = ledger();
	for slot in 0..15 {
		let record = present(&db, slot as u8 + 1, slot);
		set_status(&db, record, "FINALIZED_SUCCESS", None);
	}
	let five_free = supply(NOW, &view(&db), &chain_params());
	assert!(!is_running_low(&five_free));
	let record = present(&db, 99, 15);
	set_status(&db, record, "FINALIZED_SUCCESS", None);
	assert!(
		is_running_low(&supply(NOW, &view(&db), &chain_params())),
		"four free tokens are the reserve"
	);
}

/// Before the chain is read, the layer cannot know which tokens exist, so it
/// spends none; and an unknown allowance is not evidence of an exhausted one,
/// so recycling is not held back for it.
#[test]
fn an_allowance_not_yet_read_gives_no_token_and_is_not_running_low() {
	let db = started_store(PrivacyPolicy::fastest());
	let unknown = supply(NOW, &view(&db), &chain_params());
	assert_eq!(unknown.allowance, None);
	assert_eq!(tokens_for_new_send(&db), 0);
	assert!(!is_running_low(&unknown));
}
