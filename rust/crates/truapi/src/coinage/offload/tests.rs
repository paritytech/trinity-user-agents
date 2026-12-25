use core::time::Duration;
use std::sync::Arc;

use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		Exponent, PolicyValues, PrivacyPolicy, ReadyRule, RecycleAge,
		ledger::{
			self, AssetKind, CoinOnChain, CoinRead, EntryOnChain, EntryRead, ReadOutcome, Subject,
			record_observations,
		},
		operation::{self, Begun, OperationEnd, Retry, StepWait},
		record_params::RecordParams,
		registration::{Admission, RecordAssets},
		start::{StartContext, StartError},
		testing::{
			ENTROPY, NOW, TestWallet, chain_params, entry_in_ring, observe_allowance,
			reads_at_block_one, register_rows, set_status, unbuilt_engine,
		},
		tokens::next_period_start,
	},
	durable::DurableTxEngine,
};

mod phases;

fn offload(amount: u64) -> Offload {
	Offload {
		from: PurseId::MAIN,
		amount,
		to: [7; 32],
		initiator: Initiator::User,
		confirmed: false,
	}
}

fn key() -> OpKey {
	OpKey { scope: b"p".to_vec(), id: [1; 32] }
}

fn phase_of(wallet: &TestWallet, amount: u64) -> Phase {
	plan(&wallet.view(), &key(), &offload(amount), NOW, &chain_params())
}

/// A policy under which an entry of [`entry_seen_at`] is ready after ten minutes.
fn dwell_policy(held_back_for_user: HeldBackSpend) -> PrivacyPolicy {
	let time = Duration::from_mins(100);
	let ready_when = vec![ReadyRule::SharedTime { time, members: 1 }];
	let values = PrivacyPolicy::fastest().values().clone();
	PrivacyPolicy::new(PolicyValues { ready_when, held_back_for_user, ..values })
		.expect("the values are legal")
}

/// An entry of the main purse in `ring` with ten members, none of them unloaded. Its
/// key was first seen in the ring at `seen_at`.
fn entry_seen_at(wallet: &TestWallet, exponent: u8, ring: u32, seen_at: u64) -> Asset {
	let exponents = [Exponent::new(exponent).unwrap()];
	let on_chain = EntryOnChain { unloaded: Some(0), ..entry_in_ring(ring) };
	let read = ReadOutcome::Entry(EntryRead::Included(on_chain));
	let hold = move |tx: &rusqlite::Transaction<'_>| {
		let entry = ledger::allocate(tx, PurseId::MAIN, AssetKind::Entry, &exponents)?[0];
		let reads = reads_at_block_one(vec![(Subject::Asset(entry), read)]);
		record_observations(tx, &reads, seen_at, 255)?;
		Ok(entry)
	};
	block_on(wallet.db.write(hold)).unwrap()
}

#[test]
fn usable_entries_that_cover_the_amount_are_offboarded() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let entry = wallet.entry(4, 0);
	let Phase::Offboard(selection) = phase_of(&wallet, 10) else { panic!("an offboard") };
	assert_eq!(selection.inputs, [entry]);
}

#[test]
fn usable_coins_are_recycled_to_cover_the_deficit() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let large = wallet.coin(4);
	wallet.coin(1);
	assert_eq!(phase_of(&wallet, 9), Phase::Recycle(vec![large]), "the largest coin covers it");
}

#[test]
fn value_still_arriving_is_waited_for() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let outputs = [Exponent::new(4).unwrap()];
	let allocate = move |tx: &rusqlite::Transaction<'_>| {
		ledger::allocate(tx, PurseId::MAIN, AssetKind::Entry, &outputs)
	};
	block_on(wallet.db.write(allocate)).unwrap();
	assert_eq!(phase_of(&wallet, 10), Phase::Wait(StepWait::NextRun));
}

/// The change of an earlier payment is still being minted. It covers the payment in a
/// few seconds, so the payment must not fail for want of money.
#[test]
fn a_coin_still_being_minted_is_waited_for() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.coin(1);
	wallet.hold(PurseId::MAIN, AssetKind::Coin, 3, ReadOutcome::Failed);
	assert_eq!(phase_of(&wallet, 10), Phase::Wait(StepWait::NextRun));
}

#[test]
fn an_offload_nothing_covers_fails() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.coin(1);
	assert_eq!(phase_of(&wallet, 10), Phase::Failed);
}

#[test]
fn an_offloaded_amount_is_done() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	assert_eq!(phase_of(&wallet, 0), Phase::Done);
}

/// The payment loads its coins into vouchers anyway, and a coin of any age can be
/// loaded. Both apps use such coins, so refusing would strand money that is there.
#[test]
fn an_external_payment_uses_coins_that_are_due_for_recycling_or_too_old_to_spend() {
	let values = PrivacyPolicy::fastest().values().clone();
	let recycle_at = RecycleAge::Age(5);
	let policy =
		PrivacyPolicy::new(PolicyValues { recycle_at, max_unavailable_share: 100, ..values });
	let wallet = TestWallet::new(policy.unwrap());
	let old_coin = |exponent: u8, age| {
		let exponent = Exponent::new(exponent).unwrap();
		ReadOutcome::Coin(CoinRead::Present(CoinOnChain { exponent, age, locked_until: None }))
	};
	let due = wallet.hold(PurseId::MAIN, AssetKind::Coin, 3, old_coin(3, 6));
	let too_old = wallet.hold(PurseId::MAIN, AssetKind::Coin, 2, old_coin(2, 14));

	assert_eq!(phase_of(&wallet, 12), Phase::Recycle(vec![due, too_old]));
}

/// Both apps unload the ready vouchers alone when they are enough, then all vouchers,
/// and recycle no coin while vouchers cover the payment.
#[test]
fn entries_gaining_privacy_pay_after_the_ready_ones_and_before_any_coin() {
	let wallet = TestWallet::new(dwell_policy(HeldBackSpend::Always));
	let dwelling = entry_seen_at(&wallet, 4, 1, NOW - 100);
	let ready = entry_seen_at(&wallet, 2, 0, NOW - 10_000);
	wallet.coin(5);

	let selected = |amount| match phase_of(&wallet, amount) {
		Phase::Offboard(selection) => selection.inputs,
		other => panic!("the entries cover {amount}: {other:?}"),
	};
	assert_eq!(selected(4), [ready]);
	assert_eq!(selected(10), [ready, dwelling]);
}

/// The wait ends at the moment the balance shows the entry as ready. An earlier plan
/// would find nothing, and a later one would delay the payment.
#[test]
fn a_ripening_entry_is_waited_for_until_it_is_ready() {
	let wallet = TestWallet::new(dwell_policy(HeldBackSpend::Never));
	let entry = entry_seen_at(&wallet, 4, 0, NOW - 100);
	let params = chain_params();
	let Phase::Wait(StepWait::Until(ready_at)) = phase_of(&wallet, 10) else {
		panic!("the entry ripens")
	};

	let view = wallet.view();
	let selectability = |now| classify(&entry, &view, now, &params).selectability;
	assert!(ready_at > NOW);
	assert_ne!(selectability(ready_at - 1), Selectability::Now);
	assert_eq!(selectability(ready_at), Selectability::Now);
	let phase = plan(&view, &key(), &offload(10), ready_at, &params);
	assert!(matches!(phase, Phase::Offboard(_)), "{phase:?}");
}

/// The runtime may keep no count of the unloaded members, and then no rule tells when the
/// voucher is ready. Its value is there all the same. Counted as missing, it would end the
/// payment or make it recycle a coin that it does not need.
#[test]
fn an_entry_whose_ring_has_no_known_unloaded_count_is_waited_for() {
	let wallet = TestWallet::new(dwell_policy(HeldBackSpend::Never));
	wallet.entry(4, 0);
	assert_eq!(phase_of(&wallet, 10), Phase::Wait(StepWait::NextRun));

	wallet.coin(4);

	assert_eq!(phase_of(&wallet, 10), Phase::Wait(StepWait::NextRun));
}

/// A recycling reserves no token for the unload that follows it. The payment goes on
/// the next day, because its coins are recycled already.
#[test]
fn an_external_payment_waits_for_the_tokens_of_the_next_day() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.entry(4, 0);
	block_on(wallet.db.write(|tx| observe_allowance(tx, 0))).unwrap();
	let next_period = next_period_start(NOW, &chain_params());
	assert_eq!(next_period, 1_036_800);

	assert_eq!(phase_of(&wallet, 10), Phase::Wait(StepWait::Until(next_period)));
}

/// Begins the offload of `amount` from a wallet that has `tokens` free tokens.
fn begin_with_tokens(wallet: &TestWallet, amount: u64, tokens: u32) -> Result<Begun, StartError> {
	block_on(wallet.db.write(move |tx| observe_allowance(tx, tokens))).unwrap();
	block_on(begin(&wallet.db, &key(), offload(amount), NOW, &chain_params()))
}

/// Every other payment is refused at once when tokens are missing. This one would recycle
/// its coins first and then wait, for ever when it needs more tokens than a day has.
#[test]
fn a_payment_that_needs_more_unloads_than_free_tokens_is_not_recorded() {
	let in_two_rings = TestWallet::new(PrivacyPolicy::fastest());
	in_two_rings.entry(3, 0);
	in_two_rings.entry(3, 1);
	let of_two_coins = TestWallet::new(PrivacyPolicy::fastest());
	of_two_coins.coin(3);
	of_two_coins.coin(1);

	for (wallet, amount) in [(in_two_rings, 16), (of_two_coins, 10)] {
		let refused = begin_with_tokens(&wallet, amount, 1);
		assert!(matches!(refused, Err(StartError::NoUnloadToken)), "{refused:?}");
		assert!(wallet.view().operation(&key()).is_none());
		assert_eq!(begin_with_tokens(&wallet, amount, 2).unwrap(), Begun::New);
		assert_eq!(begin_with_tokens(&wallet, amount, 0).unwrap(), Begun::Existing);
	}
}

#[test]
fn a_payment_from_one_ring_needs_one_token() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.entry(3, 0);
	wallet.entry(3, 0);

	assert_eq!(begin_with_tokens(&wallet, 16, 1).unwrap(), Begun::New);
}

#[test]
fn only_entries_that_are_ready_spare_the_confirmation() {
	let params = chain_params();
	let wallet = TestWallet::new(dwell_policy(HeldBackSpend::AfterConfirmation));
	wallet.coin(3);
	entry_seen_at(&wallet, 3, 1, NOW - 100);
	let asks = |wallet: &TestWallet, offload: Offload| {
		needs_confirmation(&wallet.view(), &offload, NOW, &params)
	};
	assert!(asks(&wallet, offload(8)));
	assert!(!asks(&wallet, Offload { confirmed: true, ..offload(8) }));

	let always = TestWallet::new(dwell_policy(HeldBackSpend::Always));
	always.coin(3);
	assert!(!asks(&always, offload(8)), "only AfterConfirmation asks");
	let ready = TestWallet::new(PrivacyPolicy::fastest());
	ready.entry(3, 0);
	block_on(ready.db.write(|tx| observe_allowance(tx, 0))).unwrap();
	assert!(!asks(&ready, offload(8)), "a missing token is no question for the user");
	assert!(asks(&ready, offload(9)));
}
