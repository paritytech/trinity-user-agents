use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		PrivacyPolicy,
		ledger::{AssetKind, snapshot},
		operation::{OpKey, Retry},
		record_params::{Call, RecordParams, UnloadToken},
		registration::{Admission, RecordAssets},
		testing::{
			allocate_asset, chain_params, register_records, register_with_status, set_status,
			store_with_policy, unbuilt_engine, unused_quota,
		},
	},
	durable::DurableTxId,
	store::Db,
};

fn ledger() -> Db {
	store_with_policy(PrivacyPolicy::fastest())
}

fn token(slot: u32) -> TokenId {
	TokenId { collection: PersonhoodCollection::People, period: 3, slot }
}

/// Registers an unload whose last attempt presents `token`.
fn present(db: &Db, id: u8, token: TokenId) -> DurableTxId {
	let engine = unbuilt_engine(db.clone());
	let operation = OpKey { scope: b"p".to_vec(), id: [id; 32] };
	let picked = UnloadToken::Picked(token);
	let unload = RecordParams { call: Call::UnloadToCoins, retry: Retry::Never, token: picked };
	let records = vec![(RecordAssets::default(), unload.to_params())];
	register_records(&engine, &operation, Admission::Ordinary, records).unwrap()[0]
}

/// Registers an unload of a fresh entry that no attempt was built for.
fn register_waiting_unload(db: &Db, id: u8) -> DurableTxId {
	let entry = allocate_asset(db, AssetKind::Entry, 4);
	let unload = RecordAssets { inputs: vec![entry], ..RecordAssets::default() };
	register_with_status(db, id, unload, "PENDING_SUBMISSION", None)
}

fn view(db: &Db) -> Snapshot {
	block_on(db.read(snapshot)).unwrap()
}

fn is_free(db: &Db, quota: &UnloadQuota, token: TokenId) -> bool {
	quota.free_tokens(&view(db)).any(|free| free == token)
}

fn tokens_for_new_send(db: &Db) -> u32 {
	count_tokens_for_new_operation(Some(&unused_quota(20)), &view(db))
}

#[test]
fn a_token_is_free_unless_a_record_that_presents_it_may_have_used_it() {
	let db = ledger();
	let quota = unused_quota(20);
	assert!(is_free(&db, &quota, token(0)));
	let record = present(&db, 1, token(0));
	let is_free_after = |status, failure| {
		set_status(&db, record, status, failure);
		is_free(&db, &quota, token(0))
	};
	assert!(is_free_after("PENDING_SUBMISSION", None));
	assert!(!is_free_after("PENDING", None));
	assert!(is_free_after("FAILURE", Some("EXPIRED")));
	assert!(is_free_after("FAILURE", Some("REJECTED")));
	assert!(is_free_after("FAILURE", Some("ABANDONED")));
	assert!(!is_free_after("FAILURE", Some("DISPATCH_FAILED")));
	assert!(!is_free_after("PENDING_SUCCESS", None));
	assert!(!is_free_after("FINALIZED_SUCCESS", None));
}

#[test]
fn a_token_the_chain_shows_as_used_is_not_free() {
	let quota = UnloadQuota { used: BTreeSet::from([2]), ..unused_quota(4) };
	let free: Vec<TokenId> = quota.free_tokens(&view(&ledger())).collect();
	assert_eq!(free, [token(0), token(1), token(3)]);
}

/// The first send was accepted because a token was free for it. Until its
/// unload is built, no record names that token, so only the count protects it
/// from a second send.
#[test]
fn a_waiting_unload_holds_a_token() {
	let db = ledger();
	assert_eq!(tokens_for_new_send(&db), 20);

	let record = register_waiting_unload(&db, 1);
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
	let collection = PersonhoodCollection::LitePeople;
	let as_lite_person = TokenId { collection, ..token(0) };
	let unload = present(&db, 1, as_lite_person);
	set_status(&db, unload, "FINALIZED_SUCCESS", None);

	let lite_quota = UnloadQuota { collection, ..unused_quota(20) };
	assert!(!is_free(&db, &lite_quota, as_lite_person));
	assert!(is_free(&db, &unused_quota(20), token(0)));
	assert_eq!(tokens_for_new_send(&db), 20);
}

#[test]
fn unloads_since_the_last_read_are_subtracted() {
	let db = ledger();
	let submitted = present(&db, 1, token(0));
	set_status(&db, submitted, "PENDING", None);
	let used = present(&db, 2, token(2));
	set_status(&db, used, "FINALIZED_SUCCESS", None);
	assert_eq!(tokens_for_new_send(&db), 18);
}

#[test]
fn the_free_tokens_run_low_at_the_reserve() {
	let quota = |used| UnloadQuota { used: (0..used).collect(), ..unused_quota(20) };
	let view = view(&ledger());
	assert!(!is_running_low(Some(&quota(15)), &view, &chain_params()));
	assert!(
		is_running_low(Some(&quota(16)), &view, &chain_params()),
		"four free tokens are the reserve"
	);
}

/// Before the chain is read, the layer cannot know which tokens exist, so it
/// spends none; and an unknown quota is not evidence of an exhausted one, so
/// recycling is not held back for it.
#[test]
fn an_unknown_quota_gives_no_token_and_is_not_running_low() {
	let view = view(&ledger());
	assert_eq!(count_tokens_for_new_operation(None, &view), 0);
	assert!(!is_running_low(None, &view, &chain_params()));
}
