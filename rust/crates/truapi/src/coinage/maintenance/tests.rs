use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		Exponent, PeerCoin, PrivacyPolicy,
		ledger::{
			AssetKind, BlockReads, BlockRef, CoinOnChain, CoinRead, EntryOnChain, EntryRead,
			ReadOutcome, TokenId, add_installations, mark_first_scan_done, read_peer_secret,
			record_observations, store_peer_secrets,
		},
		operation::{self, OpKind, OperationRecord, Retry, StepWait},
		record_params::{Call, RecordParams, UnloadToken},
		registration::{Admission, RecordAssets},
		testing::{
			ENTROPY, FakeChain, NOW, TestWallet, chain_params, entry_in_ring, observe_allowance,
			peer_coin, register_records, set_status, stack_run, started_store, unbuilt_engine,
		},
		tokens::next_period_start,
	},
	durable::DurableTxId,
	installation::InstallationId,
	runtime::personhood::PersonhoodCollection,
};

const DAY: u64 = 86_400;

fn run(wallet: &TestWallet) -> Due {
	run_at(wallet, NOW)
}

fn run_at(wallet: &TestWallet, now: u64) -> Due {
	let engine = unbuilt_engine(wallet.db.clone());
	let params = chain_params();
	let context = StartContext { engine: &engine, params: &params, entropy: &ENTROPY };
	block_on(run_due(&context, &wallet.db, &FakeChain::default(), now)).unwrap()
}

/// An entry whose key the root of ring 2 includes. The ring ends at `expires_at`.
fn expiring_entry(expires_at: u64) -> ReadOutcome {
	let entry = EntryOnChain { closed: true, expires_at: Some(expires_at), ..entry_in_ring(2) };
	ReadOutcome::Entry(EntryRead::Included(entry))
}

fn old_coin(exponent: u8, age: u32) -> ReadOutcome {
	let exponent = Exponent::new(exponent).unwrap();
	ReadOutcome::Coin(CoinRead::Present(CoinOnChain { exponent, age, locked_until: None }))
}

fn started_operation(wallet: &TestWallet, due: &Due) -> OperationRecord {
	wallet
		.view()
		.operation(&due.started[0])
		.cloned()
		.expect("the operation is recorded")
}

/// C2 leaves every other unload of an expiring ring unbuilt, so a rescue that is not
/// recorded as one would never be built.
#[test]
fn an_entry_within_the_rescue_margin_is_rescued_once() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let entry = wallet.hold(PurseId::MAIN, AssetKind::Entry, 4, expiring_entry(NOW + DAY));
	let first = run(&wallet);
	assert_eq!(first.started.len(), 1);
	assert!(first.started[0].is_own());
	assert!(first.cannot_tell.is_empty());
	assert_eq!(started_operation(&wallet, &first).kind, OpKind::Rescue);
	let view = wallet.view();
	let rescue = view.registrations().operation_records(&first.started[0]).next().unwrap();
	assert_eq!(rescue.assets.inputs, [entry]);
	let retry = Retry::UntilDispatched(NOW + DAY);
	assert_eq!(rescue.params(), Some(RecordParams::unbuilt(Call::UnloadToCoins, retry)));
	assert!(run(&wallet).started.is_empty(), "the rescue now holds the entry");
}

/// A rescue whose dispatch failed has spent a token. Its deadline is up to a week
/// away, so a new try at each block would use up the user's free transfers of every
/// day until then.
#[test]
fn a_rescue_that_failed_is_tried_again_in_the_next_token_period() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let entry = wallet.hold(PurseId::MAIN, AssetKind::Entry, 4, expiring_entry(NOW + 5 * DAY));
	let params = chain_params();
	let period = crate::coinage::tokens::token_period_number(NOW, &params);
	fail_unload(&wallet, 1, OpKind::Rescue, entry, period);

	let same_period = run(&wallet);

	assert!(same_period.started.is_empty());
	let next_period = next_period_start(NOW, &params);
	assert_eq!(same_period.call_again_within, Some(Duration::from_secs(next_period - NOW)));
	assert_eq!(run_at(&wallet, next_period).started.len(), 1);
}

/// The tokens of the day are used up. Asked again at once, the host would call without a
/// pause until the next day, and nothing could start before then.
#[test]
fn a_rescue_without_a_free_token_waits_for_the_next_token_period() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	for exponent in [3, 4] {
		wallet.hold(PurseId::MAIN, AssetKind::Entry, exponent, expiring_entry(NOW + 5 * DAY));
	}
	block_on(wallet.db.write(|tx| observe_allowance(tx, 1))).unwrap();

	let due = run(&wallet);

	assert_eq!(due.started.len(), 1, "one unload for each denomination, and one token");
	assert_eq!(due.cannot_tell, []);
	let until_next_period = next_period_start(NOW, &chain_params()) - NOW;
	assert_eq!(due.call_again_within, Some(Duration::from_secs(until_next_period)));
}

/// Before a block has shown how many tokens a day has, the next block can start the
/// rescue.
#[test]
fn a_rescue_before_the_first_read_of_the_tokens_makes_the_sweep_say_it_cannot_tell() {
	let wallet = TestWallet { db: started_store(PrivacyPolicy::fastest()) };
	wallet.hold(PurseId::MAIN, AssetKind::Entry, 4, expiring_entry(NOW + DAY));

	let due = run(&wallet);

	assert_eq!(due.started, []);
	assert_eq!(due.cannot_tell, [PurseId::MAIN]);
	assert_eq!(due.call_again_within, Some(Duration::ZERO));
}

/// Only a rescue has one try a period. A payment that failed for its own reasons
/// must not keep the entry in the ring.
#[test]
fn an_entry_is_rescued_after_a_payment_with_it_failed() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let entry = wallet.hold(PurseId::MAIN, AssetKind::Entry, 4, expiring_entry(NOW + DAY));
	let period = crate::coinage::tokens::token_period_number(NOW, &chain_params());
	fail_unload(&wallet, 1, OpKind::Export, entry, period);

	assert_eq!(run(&wallet).started.len(), 1);
}

/// Registers an unload of `entry` as the operation `id`, and lets its dispatch fail
/// after it used a token of `period`.
fn fail_unload(wallet: &TestWallet, id: u8, kind: OpKind, entry: Asset, period: u32) {
	let key = OpKey { scope: b"test".to_vec(), id: [id; 32] };
	let begun = key.clone();
	block_on(wallet.db.write(move |tx| operation::begin(tx, &begun, kind, &[])))
		.unwrap()
		.unwrap();
	let token = TokenId { collection: PersonhoodCollection::People, period, slot: 0 };
	let params = RecordParams {
		call: Call::UnloadToCoins,
		retry: Retry::UntilDispatched(NOW + DAY),
		token: UnloadToken::Picked(token),
	};
	let assets = RecordAssets { inputs: vec![entry], outputs: Vec::new() };
	let engine = unbuilt_engine(wallet.db.clone());
	let records = vec![(assets, params.to_params())];
	let record = register_records(&engine, &key, Admission::Ordinary, records).unwrap()[0];
	set_status(&wallet.db, record, "FAILURE", Some("DISPATCH_FAILED"));
}

/// One unload creates at most 32 coins. A rescue of 40 of the largest entries in one
/// transaction would be refused until their ring is gone.
#[test]
fn a_rescue_takes_at_most_the_entries_of_one_unload() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let largest = chain_params().largest_exponent().get();
	for _ in 0..40 {
		wallet.hold(PurseId::MAIN, AssetKind::Entry, largest, expiring_entry(NOW + DAY));
	}

	let due = run(&wallet);

	let view = wallet.view();
	let unloads = |key: &OpKey| view.registrations().operation_records(key).count();
	assert_eq!(due.started.iter().map(unloads).collect::<Vec<_>>(), [1, 1]);
}

#[test]
fn a_coin_at_the_age_cutoff_is_recycled() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.hold(PurseId::MAIN, AssetKind::Coin, 3, old_coin(3, 14));
	wallet.hold(PurseId::MAIN, AssetKind::Coin, 3, old_coin(3, 2));
	let due = run(&wallet);
	assert_eq!(due.started.len(), 1, "only the coin at the cutoff");
	assert_eq!(started_operation(&wallet, &due).kind, OpKind::Recycle);
}

#[test]
fn an_unobserved_asset_makes_the_sweep_say_it_cannot_tell() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	allocate_entry(&wallet);
	let due = run(&wallet);
	assert_eq!(due.cannot_tell, [PurseId::MAIN]);
	assert_eq!(due.call_again_within, Some(Duration::ZERO));
}

/// F1 does not read an entry that was never created. Counting it as unobserved would
/// ask the host to call again at once for ever.
#[test]
fn an_entry_whose_creation_failed_does_not_count_as_unobserved() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let entry = allocate_entry(&wallet);
	let assets = RecordAssets { inputs: Vec::new(), outputs: vec![entry] };
	let params = RecordParams::unbuilt(Call::Load([1; 32]), Retry::Never).to_params();
	let engine = unbuilt_engine(wallet.db.clone());
	let key = OpKey { scope: b"test".to_vec(), id: [1; 32] };
	let records = vec![(assets, params)];
	let load = register_records(&engine, &key, Admission::Ordinary, records).unwrap()[0];
	set_status(&wallet.db, load, "FAILURE", Some("EXPIRED"));

	assert_eq!(run(&wallet), Due::default());
}

/// A payment that was sent right before a reinstall can land after the scan has read its
/// key. No later scan reads that key again.
#[test]
fn the_first_scan_waits_until_older_transactions_have_landed_or_died() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let until_scan = || time_until_default_reconstruction(&wallet.view(), &chain_params());
	observe_heads(&wallet, 100, 90);
	assert_eq!(until_scan(), None, "there is no earlier installation");

	let earlier = InstallationId([4; 32]);
	block_on(wallet.db.write(move |tx| add_installations(tx, &[earlier]))).unwrap();
	let window = chain_params().config().longest_window;
	observe_heads(&wallet, FIRST_HEAD + window + 5, FIRST_HEAD + window - 1);
	assert_eq!(until_scan(), Some(Duration::from_secs(2)), "one block is left");
	observe_heads(&wallet, FIRST_HEAD + window + 5, FIRST_HEAD + window);
	assert_eq!(until_scan(), Some(Duration::ZERO));

	block_on(wallet.db.write(move |tx| mark_first_scan_done(tx, earlier))).unwrap();
	assert_eq!(until_scan(), None, "an installation is scanned once");
}

/// The first best block that a [`TestWallet`] has observed.
const FIRST_HEAD: u32 = 1;

/// Observes nothing but the heads.
fn observe_heads(wallet: &TestWallet, best: u32, finalized: u32) {
	let at = BlockRef { number: best, hash: [1; 32] };
	let reads = BlockReads { at, finalized, run: stack_run(), reads: Vec::new() };
	block_on(wallet.db.write(move |tx| record_observations(tx, &reads, NOW, 255))).unwrap();
}

/// An entry of the main purse that no block has shown.
fn allocate_entry(wallet: &TestWallet) -> Asset {
	let outputs = [Exponent::new(2).unwrap()];
	let allocate = move |tx: &rusqlite::Transaction<'_>| {
		ledger::allocate(tx, PurseId::MAIN, AssetKind::Entry, &outputs)
	};
	block_on(wallet.db.write(allocate)).unwrap()[0]
}

#[test]
fn the_host_may_wait_until_the_next_ring_reaches_its_rescue_margin() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.hold(PurseId::MAIN, AssetKind::Entry, 4, expiring_entry(NOW + 30 * DAY));
	let due = run(&wallet);
	assert!(due.started.is_empty());
	assert_eq!(due.call_again_within, Some(Duration::from_secs(23 * DAY)));
}

/// While the app is closed only the host's own call can continue a payment that waits
/// for a known time.
#[test]
fn the_host_may_wait_until_the_stored_wait_of_an_operation_ends() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let key = OpKey { scope: b"test".to_vec(), id: [1; 32] };
	let store = move |tx: &rusqlite::Transaction<'_>| {
		operation::begin(tx, &key, OpKind::Offload, &[])?.expect("the key is new");
		operation::record_step_wait(tx, &key, StepWait::Until(NOW + 90))
	};
	block_on(wallet.db.write(store)).unwrap();

	assert_eq!(run(&wallet).call_again_within, Some(Duration::from_secs(90)));
}

/// A product can repeat a top-up from the same coin after its first try failed. The
/// second try signs with its own copy of the key.
#[test]
fn the_cleanup_deletes_only_the_key_of_the_claim_that_ended() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = peer_coin(1);
	let failed = claim(&wallet, 1, &coin);
	set_status(&wallet.db, failed, "FAILURE", Some("EXPIRED"));
	claim(&wallet, 2, &coin);
	let has_key = |id: u8| {
		let (key, account) = (claim_key(id), coin.account());
		let read = wallet.db.read(move |conn| read_peer_secret(conn, &key, &account));
		block_on(read).unwrap().is_some()
	};

	run(&wallet);

	assert!(!has_key(1), "the first claim has ended");
	assert!(has_key(2), "the second claim is open");
}

fn claim_key(id: u8) -> OpKey {
	OpKey { scope: b"product".to_vec(), id: [id; 32] }
}

/// Registers a claim of `coin` as the operation `id`, with the key it signs with.
fn claim(wallet: &TestWallet, id: u8, coin: &PeerCoin) -> DurableTxId {
	let (key, stored) = (claim_key(id), coin.clone());
	block_on(wallet.db.write(move |tx| store_peer_secrets(tx, &key, &[stored]))).unwrap();
	let assets =
		RecordAssets { inputs: vec![Asset::PeerCoin(coin.account())], outputs: Vec::new() };
	let params = RecordParams::unbuilt(Call::Transfer, Retry::Until(NOW + DAY)).to_params();
	let engine = unbuilt_engine(wallet.db.clone());
	let records = vec![(assets, params)];
	register_records(&engine, &claim_key(id), Admission::Import, records).unwrap()[0]
}
