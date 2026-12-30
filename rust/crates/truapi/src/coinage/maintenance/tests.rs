use futures::executor::block_on;
use parity_scale_codec::Encode;
use subxt::utils::AccountId32;

use super::*;
use crate::{
	coinage::{
		Asset, Exponent, Initiator, PeerCoin, PolicyValues, PrivacyPolicy, RecycleAge,
		ledger::{
			AssetKind, EntryOnChain, EntryRead, allocate, begin_delete, create_purse,
			read_peer_secret, store_peer_secrets,
		},
		operation::{self, OpKind, OperationRecord, Retry, StepWait},
		record_params::{Call, RecordParams, UnloadToken},
		registration::{Admission, RecordAssets},
		testing::{
			ENTROPY, FakeChain, NOW, TestWallet, allocate_asset, chain_params, entry_in_ring,
			hold_coin, hold_entry, observe_entry, peer_coin, present_coin, quota_at,
			register_records, set_status, tracker_knowing, unbuilt_engine,
		},
		tokens::{TokenId, UnloadQuotaTracker, next_period_start, token_period_number},
	},
	durable::DurableTxId,
	runtime::personhood::PersonhoodCollection,
};

const DAY: u64 = 86_400;

/// Runs what is due now, while 20 unload tokens are free.
fn run(wallet: &TestWallet) -> MaintenanceReport {
	run_at(wallet, NOW)
}

fn run_at(wallet: &TestWallet, now: u64) -> MaintenanceReport {
	run_with_tokens(wallet, now, &tracker_knowing(Some(quota_at(now, 20)), []))
}

/// Runs what is due at `now`, with the free tokens that `quota_tracker` knows.
fn run_with_tokens(
	wallet: &TestWallet,
	now: u64,
	quota_tracker: &UnloadQuotaTracker,
) -> MaintenanceReport {
	let (engine, params) = (unbuilt_engine(wallet.db.clone()), chain_params());
	let context = StartContext {
		store: &wallet.db,
		engine: &engine,
		quota_tracker,
		params: &params,
		entropy: &ENTROPY,
	};
	block_on(run_due(&context, &FakeChain::default(), now)).unwrap()
}

/// An entry whose key the root of ring 2 includes. The ring ends at `expires_at`.
fn expiring_entry(expires_at: u64) -> EntryRead {
	let entry = EntryOnChain { closed: true, expires_at: Some(expires_at), ..entry_in_ring(2) };
	EntryRead::Included(entry)
}

/// Holds such an entry in the main purse.
fn hold_expiring_entry(wallet: &TestWallet, exponent: u8, expires_at: u64) -> Asset {
	hold_entry(&wallet.db, exponent, expiring_entry(expires_at), NOW - 100)
}

fn started_operation(wallet: &TestWallet, report: &MaintenanceReport) -> OperationRecord {
	wallet
		.view()
		.operation(&report.started[0])
		.cloned()
		.expect("the operation is recorded")
}

/// The submission policy ends every other unload of an expiring ring, so a rescue that is not
/// recorded as one would never be built.
#[test]
fn an_entry_within_the_rescue_margin_is_rescued_once() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let entry = hold_expiring_entry(&wallet, 4, NOW + DAY);
	let first = run(&wallet);
	assert_eq!(first.started.len(), 1);
	assert!(first.started[0].is_own());
	assert!(first.purses_to_check_again.is_empty());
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
	let entry = hold_expiring_entry(&wallet, 4, NOW + 5 * DAY);
	let params = chain_params();
	let period = token_period_number(NOW, &params);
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
		hold_expiring_entry(&wallet, exponent, NOW + 5 * DAY);
	}
	let one_token = tracker_knowing(Some(quota_at(NOW, 1)), []);

	let due = run_with_tokens(&wallet, NOW, &one_token);

	assert_eq!(due.started.len(), 1, "one unload for each denomination, and one token");
	assert_eq!(due.purses_to_check_again, []);
	let until_next_period = next_period_start(NOW, &chain_params()) - NOW;
	assert_eq!(due.call_again_within, Some(Duration::from_secs(until_next_period)));
}

/// Nobody knows yet how many tokens a day has. The rescue can start as soon as the read in
/// the background has answered. A run at each block must not read the chain itself, so the
/// tracker has no answer scripted.
#[test]
fn a_rescue_before_the_first_read_of_the_tokens_makes_the_sweep_say_it_cannot_tell() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	hold_expiring_entry(&wallet, 4, NOW + DAY);

	let due = run_with_tokens(&wallet, NOW, &tracker_knowing(None, []));

	assert_eq!(due.started, []);
	assert_eq!(due.purses_to_check_again, [PurseId::MAIN]);
	assert_eq!(due.call_again_within, Some(Duration::ZERO));
}

/// Only a rescue has one try a period. A payment that failed for its own reasons
/// must not keep the entry in the ring.
#[test]
fn an_entry_is_rescued_after_a_payment_with_it_failed() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let entry = hold_expiring_entry(&wallet, 4, NOW + DAY);
	let period = token_period_number(NOW, &chain_params());
	fail_unload(&wallet, 1, OpKind::Export, entry, period);

	assert_eq!(run(&wallet).started.len(), 1);
}

/// Registers an unload of `entry` as the operation `id`, and lets its dispatch fail
/// after it used a token of `period`.
fn fail_unload(wallet: &TestWallet, id: u8, kind: OpKind, entry: Asset, period: u32) {
	let key = OpKey { scope: b"test".to_vec(), id: [id; 32] };
	let begun = key.clone();
	let begin = move |tx: &rusqlite::Transaction<'_>| operation::begin(tx, &begun, kind, &[]);
	block_on(wallet.db.write_interactive(begin)).unwrap();
	let token = TokenId::new(PersonhoodCollection::People, period, 0);
	let params = RecordParams::unbuilt(Call::UnloadToCoins, Retry::UntilDispatched(NOW + DAY))
		.with_token(UnloadToken::Picked(token));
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
		hold_expiring_entry(&wallet, largest, NOW + DAY);
	}

	let due = run(&wallet);

	let view = wallet.view();
	let unloads = |key: &OpKey| view.registrations().operation_records(key).count();
	assert_eq!(due.started.iter().map(unloads).collect::<Vec<_>>(), [1, 1]);
}

#[test]
fn a_coin_at_the_age_cutoff_is_recycled() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	hold_coin(&wallet.db, 3, present_coin(3, 14, None), NOW - 100);
	hold_coin(&wallet.db, 3, present_coin(3, 2, None), NOW - 100);
	let due = run(&wallet);
	assert_eq!(due.started.len(), 1, "only the coin at the cutoff");
	assert_eq!(started_operation(&wallet, &due).kind, OpKind::Recycle);
}

#[test]
fn an_unobserved_asset_makes_the_sweep_say_it_cannot_tell() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	allocate_asset(&wallet.db, AssetKind::Entry, 2);
	let due = run(&wallet);
	assert_eq!(due.purses_to_check_again, [PurseId::MAIN]);
	assert_eq!(due.call_again_within, Some(Duration::ZERO));
}

/// No round reads an entry that was never created. Counting it as unobserved would
/// ask the host to call again at once for ever.
#[test]
fn an_entry_whose_creation_failed_does_not_count_as_unobserved() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let entry = allocate_asset(&wallet.db, AssetKind::Entry, 2);
	let assets = RecordAssets { inputs: Vec::new(), outputs: vec![entry] };
	let params = RecordParams::unbuilt(Call::Load(AccountId32([1; 32])), Retry::Never).to_params();
	let engine = unbuilt_engine(wallet.db.clone());
	let key = OpKey { scope: b"test".to_vec(), id: [1; 32] };
	let records = vec![(assets, params)];
	let load = register_records(&engine, &key, Admission::Ordinary, records).unwrap()[0];
	set_status(&wallet.db, load, "FAILURE", Some("EXPIRED"));

	assert_eq!(run(&wallet), MaintenanceReport::default());
}

#[test]
fn the_host_may_wait_until_the_next_ring_reaches_its_rescue_margin() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	hold_expiring_entry(&wallet, 4, NOW + 30 * DAY);
	let due = run(&wallet);
	assert!(due.started.is_empty());
	assert_eq!(due.call_again_within, Some(Duration::from_secs(23 * DAY)));
}

/// While the app is closed only the host's own call can continue an offload that waits
/// for a known time.
#[test]
fn the_host_may_wait_until_the_stored_wait_of_an_operation_ends() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let key = OpKey { scope: b"test".to_vec(), id: [1; 32] };
	let store = move |tx: &rusqlite::Transaction<'_>| {
		operation::begin(tx, &key, OpKind::Offload, &[]).expect("the key is new");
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
	register_records(&engine, &claim_key(id), Admission::Ordinary, records).unwrap()[0]
}

/// Nothing new may go into a purse that is being deleted, or its deletion would never end.
#[test]
fn a_rescue_from_a_purse_that_is_being_deleted_goes_into_the_purse_that_it_drains_into() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let exponent = Exponent::new(4).unwrap();
	let hold_in_deleted_purse = move |tx: &rusqlite::Transaction<'_>| {
		let purse = create_purse(tx, "Product".into(), Vec::new(), NOW)?;
		let entry = allocate(tx, purse, AssetKind::Entry, &[Some(exponent)])?[0];
		begin_delete(tx, purse, PurseId::MAIN).map(|()| entry)
	};
	let entry = block_on(wallet.db.write_interactive(hold_in_deleted_purse)).unwrap();
	observe_entry(&wallet.db, entry, expiring_entry(NOW + DAY), NOW - 100);

	let due = run(&wallet);

	let view = wallet.view();
	let rescue = view.registrations().operation_records(&due.started[0]).next().unwrap();
	assert_eq!(rescue.assets.inputs, [entry]);
	let receiving: Vec<_> = rescue.assets.outputs.iter().map(Asset::purse).collect();
	assert_eq!(receiving, [Some(PurseId::MAIN)]);
}

/// The sweep and the offload are planned on the same state, so both want the old coin. The
/// offload must not end for that. Its money comes back as an entry.
#[test]
fn an_offload_whose_coin_the_sweep_takes_in_the_same_run_goes_on_later() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = hold_coin(&wallet.db, 3, present_coin(3, 14, None), NOW - 100);
	let offload_key = OpKey { scope: b"test".to_vec(), id: [1; 32] };
	let arguments = offload::Offload {
		from: PurseId::MAIN,
		amount: 8,
		to: AccountId32([7; 32]),
		initiator: Initiator::User,
		held_back_confirmed: false,
	};
	let key = offload_key.clone();
	let begin = move |tx: &rusqlite::Transaction<'_>| {
		operation::begin(tx, &key, OpKind::Offload, &arguments.encode())
	};
	block_on(wallet.db.write_interactive(begin)).unwrap();

	let due = run(&wallet);
	run(&wallet);

	let view = wallet.view();
	let recycling = view.registrations().operation_records(&due.started[0]).next().unwrap();
	assert_eq!(recycling.assets.inputs, [coin]);
	let operation = view.operation(&offload_key).unwrap();
	assert_eq!(operation.end, None);
	assert_eq!(operation.step_wait, Some(StepWait::NextRun));
}

/// Nobody knows yet whether the user has tokens, as right after each start of the app. A user
/// in no personhood ring has none, and could not spend the entries that recycling makes. A coin
/// at the age limit cannot be spent as a coin any more, so it loses nothing.
#[test]
fn only_coins_at_the_age_cutoff_are_recycled_while_the_free_tokens_are_not_known() {
	let wallet = TestWallet::new(recycling_policy());
	let due = hold_coin(&wallet.db, 3, present_coin(3, 5, None), NOW - 100);
	let too_old = hold_coin(&wallet.db, 3, present_coin(3, 14, None), NOW - 100);
	let recycled_coins = |report: &MaintenanceReport| -> Vec<Asset> {
		let view = wallet.view();
		let records = |key| view.registrations().operation_records(key);
		report
			.started
			.iter()
			.flat_map(records)
			.flat_map(|facts| facts.assets.inputs.clone())
			.collect()
	};

	let unknown = run_with_tokens(&wallet, NOW, &tracker_knowing(None, []));
	assert_eq!(recycled_coins(&unknown), [too_old]);

	let known = run(&wallet);
	assert_eq!(recycled_coins(&known), [due]);
}

/// A policy that recycles every coin of age 5.
fn recycling_policy() -> PrivacyPolicy {
	let values = PrivacyPolicy::fastest().values().clone();
	let recycle_at = RecycleAge::Age(5);
	PrivacyPolicy::new(PolicyValues { recycle_at, max_unavailable_share: 100, ..values })
		.expect("the values are legal")
}

/// The value of an entry is lost with its ring, so the last token goes to the ring that ends
/// first.
#[test]
fn the_last_token_rescues_the_ring_that_ends_first() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	hold_expiring_entry(&wallet, 4, NOW + 5 * DAY);
	let urgent = hold_expiring_entry(&wallet, 3, NOW + DAY);
	let one_token = tracker_knowing(Some(quota_at(NOW, 1)), []);

	let report = run_with_tokens(&wallet, NOW, &one_token);

	let view = wallet.view();
	let rescue = view.registrations().operation_records(&report.started[0]).next().unwrap();
	assert_eq!(report.started.len(), 1);
	assert_eq!(rescue.assets.inputs, [urgent]);
}

/// Only the caller of a top-up runs its first step. All later ones come from here.
#[test]
fn an_open_top_up_goes_on_with_each_run() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let key = OpKey { scope: b"test".to_vec(), id: [1; 32] };
	let top_up = top_up::TopUp { from: AccountId32([5; 32]), amount: 8, into: PurseId::MAIN };
	block_on(top_up::begin(&wallet.db, &key, &top_up, NOW + DAY)).unwrap();

	run(&wallet);

	let operation = wallet.view().operation(&key).cloned().unwrap();
	assert_eq!(operation.step_wait, Some(StepWait::Until(NOW + 30)), "its payer holds nothing yet");
}
