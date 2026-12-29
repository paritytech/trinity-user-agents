use core::time::Duration;
use std::{collections::BTreeSet, sync::Arc};

use futures::executor::block_on;
use parking_lot::Mutex;

use super::*;
use crate::{
	chain::HashAndNumber,
	coinage::{
		ChainParams, PolicyValues, PrivacyPolicy, ReadyRule, RecycleAge,
		ledger::{AssetKind, EntryOnChain, EntryRead, ReadFailed},
		operation::{self, Begun, OperationEnd, Retry, StepWait},
		record_params::RecordParams,
		registration::{Admission, RecordAssets},
		start::{StartContext, StartError},
		step_runner::StepRunner,
		testing::{
			ENTROPY, NOW, PERSON_RING, TestWallet, allocate_asset, chain_params, entry_in_ring,
			hold_coin, hold_entry, observe_entry, present_coin, quota_at, register_records,
			register_with_status, set_status, spend, tracker_knowing, unbuilt_engine,
		},
		tokens::{
			MemberTokens, UnloadQuota, UnloadQuotaSource, UnloadQuotaTracker, next_period_start,
		},
	},
	durable::{DurableTxEngine, PolicyParams},
};

mod steps;

/// The account that the payments here go to.
const PAYEE: AccountId32 = AccountId32([7; 32]);

fn offload(amount: u64) -> Offload {
	Offload {
		from: PurseId::MAIN,
		amount,
		to: PAYEE,
		initiator: Initiator::User,
		held_back_confirmed: false,
	}
}

fn key() -> OpKey {
	OpKey { scope: b"p".to_vec(), id: [1; 32] }
}

/// The next step of an offload of `amount` while 20 unload tokens are free.
fn step_of(wallet: &TestWallet, amount: u64) -> OffloadStep {
	step_with_tokens(wallet, amount, NOW, 20)
}

fn step_with_tokens(wallet: &TestWallet, amount: u64, now: u64, tokens: u32) -> OffloadStep {
	let (view, quota, params) = (wallet.view(), quota_at(now, tokens), chain_params());
	let facts = WalletFacts { view: &view, quota: Some(&quota), now, params: &params };
	OffloadPlanner { facts, key: &key(), offload: &offload(amount) }.next_step()
}

/// A policy under which an entry of [`entry_seen_at`] is ready after ten minutes.
fn waiting_policy(held_back_for_user: HeldBackSpend) -> PrivacyPolicy {
	let time = Duration::from_mins(100);
	let ready_when = vec![ReadyRule::SharedTime { time, members: 1 }];
	let values = PrivacyPolicy::fastest().values().clone();
	PrivacyPolicy::new(PolicyValues { ready_when, held_back_for_user, ..values })
		.expect("the values are legal")
}

/// An entry of the main purse in `ring` with ten members, none of them unloaded. Its
/// key was first seen in the ring at `seen_at`.
fn entry_seen_at(wallet: &TestWallet, exponent: u8, ring: u32, seen_at: u64) -> Asset {
	let on_chain = EntryOnChain { unloaded: Some(0), ..entry_in_ring(ring) };
	hold_entry(&wallet.db, exponent, EntryRead::Included(on_chain), seen_at)
}

#[test]
fn usable_entries_that_cover_the_amount_are_paid_out() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let entry = wallet.add_entry(4, 0);
	let OffloadStep::PayOut(selection) = step_of(&wallet, 10) else { panic!("a payout") };
	assert_eq!(selection.inputs(), [entry]);
}

#[test]
fn usable_coins_are_recycled_to_cover_the_deficit() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let large = wallet.add_coin(4);
	wallet.add_coin(1);
	assert_eq!(
		step_of(&wallet, 9),
		OffloadStep::Recycle(vec![large]),
		"the largest coin covers it"
	);
}

#[test]
fn value_still_arriving_is_waited_for() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	allocate_asset(&wallet.db, AssetKind::Entry, 4);
	assert_eq!(step_of(&wallet, 10), OffloadStep::Wait(StepWait::NextRun));
}

/// The change of an earlier payment is still being minted. It covers the payment in a
/// few seconds, so the payment must not fail for want of money.
#[test]
fn a_coin_still_being_minted_is_waited_for() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(1);
	allocate_asset(&wallet.db, AssetKind::Coin, 3);
	assert_eq!(step_of(&wallet, 10), OffloadStep::Wait(StepWait::NextRun));
}

#[test]
fn an_offload_nothing_covers_fails() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(1);
	assert_eq!(step_of(&wallet, 10), OffloadStep::Failed);
}

#[test]
fn an_offloaded_amount_is_done() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	assert_eq!(step_of(&wallet, 0), OffloadStep::Done);
}

/// The payment loads its coins into entries anyway, and a coin of any age can be
/// loaded. Both apps use such coins, so refusing would strand money that is there.
#[test]
fn an_external_payment_uses_coins_that_are_due_for_recycling_or_too_old_to_spend() {
	let values = PrivacyPolicy::fastest().values().clone();
	let recycle_at = RecycleAge::Age(5);
	let policy =
		PrivacyPolicy::new(PolicyValues { recycle_at, max_unavailable_share: 100, ..values });
	let wallet = TestWallet::new(policy.unwrap());
	let due = hold_coin(&wallet.db, 3, present_coin(3, 6, None), NOW);
	let too_old = hold_coin(&wallet.db, 2, present_coin(2, 14, None), NOW);

	assert_eq!(step_of(&wallet, 12), OffloadStep::Recycle(vec![due, too_old]));
}

/// Both apps unload the ready entries alone when they are enough, then all entries,
/// and recycle no coin while entries cover the payment.
#[test]
fn entries_gaining_privacy_pay_after_the_ready_ones_and_before_any_coin() {
	let wallet = TestWallet::new(waiting_policy(HeldBackSpend::Always));
	let waiting = entry_seen_at(&wallet, 4, 1, NOW - 100);
	let ready = entry_seen_at(&wallet, 2, 0, NOW - 10_000);
	wallet.add_coin(5);

	let selected = |amount| match step_of(&wallet, amount) {
		OffloadStep::PayOut(selection) => selection.inputs().to_vec(),
		other => panic!("the entries cover {amount}: {other:?}"),
	};
	assert_eq!(selected(4), [ready]);
	assert_eq!(selected(10), [ready, waiting]);
}

/// The wait ends at the moment the balance shows the entry as ready. An earlier plan
/// would find nothing, and a later one would delay the payment.
#[test]
fn an_entry_that_becomes_ready_is_waited_for_until_then() {
	let wallet = TestWallet::new(waiting_policy(HeldBackSpend::Never));
	let entry = entry_seen_at(&wallet, 4, 0, NOW - 100);
	let params = chain_params();
	let OffloadStep::Wait(StepWait::Until(ready_at)) = step_of(&wallet, 10) else {
		panic!("the entry becomes ready")
	};

	let view = wallet.view();
	let selectability = |now| {
		let facts = WalletFacts { view: &view, quota: None, now, params: &params };
		let assets = classify_purse(facts, PurseId::MAIN);
		assert_eq!(assets[0].record().asset, entry);
		assets[0].selectability()
	};
	assert!(ready_at > NOW);
	assert_ne!(selectability(ready_at - 1), Selectability::Now);
	assert_eq!(selectability(ready_at), Selectability::Now);
	let step = step_with_tokens(&wallet, 10, ready_at, 20);
	assert!(matches!(step, OffloadStep::PayOut(_)), "{step:?}");
}

/// Any block can show the arriving entry, and the time of the other one says nothing about
/// it. A payment that slept until that time could wait for a day without need.
#[test]
fn a_payment_that_also_needs_an_arriving_entry_waits_only_for_the_next_block() {
	let wallet = TestWallet::new(waiting_policy(HeldBackSpend::Never));
	entry_seen_at(&wallet, 3, 0, NOW - 100);
	allocate_asset(&wallet.db, AssetKind::Entry, 3);
	assert_eq!(step_of(&wallet, 10), OffloadStep::Wait(StepWait::NextRun));
}

/// The runtime may keep no count of the unloaded members, and then no rule tells when the
/// entry is ready. Its value is there all the same. Counted as missing, it would end the
/// payment or make it recycle a coin that it does not need.
#[test]
fn an_entry_whose_ring_has_no_known_unloaded_count_is_waited_for() {
	let wallet = TestWallet::new(waiting_policy(HeldBackSpend::Never));
	wallet.add_entry(4, 0);
	assert_eq!(step_of(&wallet, 10), OffloadStep::Wait(StepWait::NextRun));

	wallet.add_coin(4);

	assert_eq!(step_of(&wallet, 10), OffloadStep::Wait(StepWait::NextRun));
}

/// Without a token the payment waits for the next day, although its entries are ready.
#[test]
fn a_payment_without_a_free_token_waits_for_one() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	assert_eq!(step_with_tokens(&wallet, 10, NOW, 0), OffloadStep::AwaitToken);
}

/// Begins the offload of `amount` from a wallet that has `tokens` free tokens, also when they
/// are read again.
fn begin_with_tokens(wallet: &TestWallet, amount: u64, tokens: u32) -> Result<Begun, StartError> {
	let quota = quota_at(NOW, tokens);
	begin_with_tracker(wallet, amount, tracker_knowing(Some(quota.clone()), [Ok(quota)]))
}

fn begin_with_tracker(
	wallet: &TestWallet,
	amount: u64,
	quota_tracker: UnloadQuotaTracker,
) -> Result<Begun, StartError> {
	let (engine, params) = (unbuilt_engine(wallet.db.clone()), chain_params());
	let context = StartContext {
		store: &wallet.db,
		engine: &engine,
		quota_tracker: &quota_tracker,
		params: &params,
		entropy: &ENTROPY,
	};
	block_on(begin(&context, &key(), offload(amount), NOW))
}

/// Every other payment is refused at once when tokens are missing. This one would recycle
/// its coins first and then wait, for ever when it needs more tokens than a day has.
#[test]
fn a_payment_that_needs_more_unloads_than_free_tokens_is_not_recorded() {
	let in_two_rings = TestWallet::new(PrivacyPolicy::fastest());
	in_two_rings.add_entry(3, 0);
	in_two_rings.add_entry(3, 1);
	let of_two_coins = TestWallet::new(PrivacyPolicy::fastest());
	of_two_coins.add_coin(3);
	of_two_coins.add_coin(1);

	for (wallet, amount) in [(in_two_rings, 16), (of_two_coins, 10)] {
		let refused = begin_with_tokens(&wallet, amount, 1);
		assert!(matches!(refused, Err(StartError::NoUnloadToken)), "{refused:?}");
		assert!(wallet.view().operation(&key()).is_none());
		assert_eq!(begin_with_tokens(&wallet, amount, 2).unwrap(), Begun::New);
		assert_eq!(begin_with_tokens(&wallet, amount, 0).unwrap(), Begun::Existing);
	}
}

/// Without a connection nobody knows the number. A thousand tokens may be free, so the
/// payment begins like every other one, and no read holds it up.
#[test]
fn a_payment_is_recorded_while_nobody_knows_how_many_tokens_are_free() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);

	let begun = begin_with_tracker(&wallet, 10, tracker_knowing(None, []));

	assert_eq!(begun.unwrap(), Begun::New);
}

/// The user has become a member of People since the tokens were read.
#[test]
fn a_payment_is_recorded_when_a_second_read_shows_enough_tokens() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	let tracker = tracker_knowing(Some(quota_at(NOW, 0)), [Ok(quota_at(NOW, 1))]);

	assert_eq!(begin_with_tracker(&wallet, 10, tracker).unwrap(), Begun::New);
}

#[test]
fn a_payment_from_one_ring_needs_one_token() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(3, 0);
	wallet.add_entry(3, 0);

	assert_eq!(begin_with_tokens(&wallet, 16, 1).unwrap(), Begun::New);
}

#[test]
fn only_entries_that_are_ready_spare_the_confirmation() {
	let params = chain_params();
	let wallet = TestWallet::new(waiting_policy(HeldBackSpend::AfterConfirmation));
	wallet.add_coin(3);
	entry_seen_at(&wallet, 3, 1, NOW - 100);
	let asks_with_tokens = |wallet: &TestWallet, offload: Offload, tokens| {
		let (view, quota) = (wallet.view(), quota_at(NOW, tokens));
		let facts = WalletFacts { view: &view, quota: Some(&quota), now: NOW, params: &params };
		needs_confirmation(facts, &offload)
	};
	let asks = |wallet: &TestWallet, offload| asks_with_tokens(wallet, offload, 20);
	assert!(asks(&wallet, offload(8)));
	assert!(!asks(&wallet, Offload { held_back_confirmed: true, ..offload(8) }));

	let always = TestWallet::new(waiting_policy(HeldBackSpend::Always));
	always.add_coin(3);
	assert!(!asks(&always, offload(8)), "only AfterConfirmation asks");
	let ready = TestWallet::new(PrivacyPolicy::fastest());
	ready.add_entry(3, 0);
	let asks_without_token = asks_with_tokens(&ready, offload(8), 0);
	assert!(!asks_without_token, "a missing token is no question for the user");
	assert!(asks(&ready, offload(9)));
}
