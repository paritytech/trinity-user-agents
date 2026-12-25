//! When a waiting transaction is built, keeps waiting and ends (C2 invariants 3
//! and 5).

use std::sync::atomic::AtomicUsize;

use super::*;
use crate::{
	coinage::{
		assembly::KeypairFunding,
		ledger::{CoinRead, EntryRead, TokenId, mark_disclosed},
		operation::{self, OpKind},
		testing::{coin_read, place_in_ring, set_status},
	},
	runtime::personhood::PersonhoodCollection,
};

fn token(slot: u32) -> TokenId {
	let period = crate::coinage::tokens::token_period_number(NOW, &chain_params());
	TokenId { collection: PersonhoodCollection::People, period, slot }
}

/// Begins the operation `id`, which [`Bench::register`] registers records of.
fn begin(bench: &Bench, id: u8, kind: OpKind) {
	let begin = move |tx: &rusqlite::Transaction<'_>| {
		operation::begin(tx, &OpKey::own([id; 32]), kind, &[])
	};
	block_on(bench.wallet.db.write(begin)).unwrap().unwrap();
}

#[test]
fn nothing_is_built_before_the_layer_started_or_while_the_runtime_check_fails() {
	let bench = Bench::new();
	let (claim, coin) = bench.claim(1);
	bench.put_coin(coin.account(), chain_coin());
	bench.observe(Asset::PeerCoin(coin.account()), coin_read(2));
	let not_started = CoinageDeps { running: Running::new(), ..bench.deps() };

	assert_eq!(bench.answers_of(not_started, &[claim]), [asks_again()]);
	bench.running.update(|state| state.check_failed = true);
	assert_eq!(bench.answer(claim), asks_again());
	bench.running.update(|state| state.check_failed = false);
	assert!(is_built(&bench.answer(claim)));
}

/// Until the installation is in the registry, value placed under it could
/// be found only through this store, so nothing is built (G3 invariant 4).
#[test]
fn nothing_is_built_before_the_installation_is_registered() {
	let bench = Bench::over(TestWallet::new(PrivacyPolicy::fastest()));
	let (claim, coin) = bench.claim(1);
	bench.observe(Asset::PeerCoin(coin.account()), coin_read(2));

	assert_eq!(bench.answer(claim), asks_again());
	bench.wallet.register_installation();
	assert!(is_built(&bench.answer(claim)));
}

/// A stack that names no registry has nothing to wait for, so its wallet is
/// built at once, as NFT purses are, and stays unrecoverable from the seed.
#[test]
fn without_a_registry_nothing_waits_for_a_registration() {
	let bench = Bench::over(TestWallet::new(PrivacyPolicy::fastest()));
	let (claim, coin) = bench.claim(1);
	bench.observe(Asset::PeerCoin(coin.account()), coin_read(2));
	let deps = CoinageDeps { contract: None, ..bench.deps() };

	assert!(is_built(&bench.answers_of(deps, &[claim])[0]));
}

/// The coin is not on the chain of a node that still syncs. After the deadline
/// that would end the claim, although the coin is there.
#[test]
fn a_node_that_is_behind_decides_nothing() {
	let bench = Bench::new();
	let (claim, _) = bench.claim(1);
	bench.set_clock(DEADLINE + 1);
	let seen_finalized = ledger::BlockReads { finalized: 11, ..reads_at_block_one(Vec::new()) };
	let observe = move |tx: &rusqlite::Transaction<'_>| {
		ledger::record_observations(tx, &seen_finalized, NOW, 255)
	};
	block_on(bench.wallet.db.write(observe)).unwrap();

	assert_eq!(bench.answer(claim), asks_again());
	*bench.chain.finalized.lock() = Some(11);
	assert!(is_given_up(&bench.answer(claim)));
}

/// The claim names its coin, so that the first block which shows it starts the
/// claim at once.
#[test]
fn a_claim_waits_for_its_coin_until_the_deadline() {
	let bench = Bench::new();
	let (claim, coin) = bench.claim(1);
	let input = Asset::PeerCoin(coin.account());
	assert_eq!(bench.answer(claim), waits_for(CoinageWaitTag::Input(input)));

	bench.observe(input, ReadOutcome::Coin(CoinRead::Absent));
	bench.set_clock(DEADLINE);
	assert_eq!(bench.answer(claim), waits_for(CoinageWaitTag::Input(input)));
	bench.set_clock(DEADLINE + 1);
	assert!(is_given_up(&bench.answer(claim)));
}

/// The app was closed when the coin landed, and it opens after the deadline. The
/// stored read still says that the coin is absent.
#[test]
fn a_claim_past_its_deadline_reads_the_chain_before_it_ends() {
	let bench = Bench::new();
	let (claim, coin) = bench.claim(1);
	let input = Asset::PeerCoin(coin.account());
	bench.observe(input, ReadOutcome::Coin(CoinRead::Absent));
	bench.put_coin(coin.account(), chain_coin());
	bench.set_clock(DEADLINE + 1_000);

	bench.chain.failing.store(true, Ordering::SeqCst);
	assert_eq!(bench.answer(claim), waits_for(CoinageWaitTag::Input(input)));
	bench.chain.failing.store(false, Ordering::SeqCst);
	assert!(is_built(&bench.answer(claim)));
}

/// A lock ends, so a locked coin is not a missing one.
#[test]
fn a_locked_coin_keeps_its_claim_waiting_after_the_deadline() {
	let bench = Bench::new();
	let (claim, coin) = bench.claim(1);
	let locked = ChainCoin { locked_until: Some(DEADLINE + 60), ..chain_coin() };
	bench.put_coin(coin.account(), locked);
	bench.set_clock(DEADLINE + 1);

	let input = Asset::PeerCoin(coin.account());
	assert_eq!(bench.answer(claim), waits_for(CoinageWaitTag::Input(input)));
}

/// The key was deleted with the end of an earlier start of the claim, so no later
/// build can succeed either.
#[test]
fn a_claim_without_its_key_ends() {
	let bench = Bench::new();
	let (claim, coin) = bench.claim(1);
	let account = coin.account();
	bench.observe(Asset::PeerCoin(account), coin_read(2));
	let ended = vec![(OpKey::own([1; 32]), account)];
	let delete = move |tx: &rusqlite::Transaction<'_>| ledger::delete_peer_secrets(tx, &ended);
	block_on(bench.wallet.db.write(delete)).unwrap();

	assert!(is_given_up(&bench.answer(claim)));
}

/// Without a deadline such a transaction would hold its other inputs for ever.
#[test]
fn a_transaction_that_never_retries_ends_when_its_coin_is_not_there() {
	let bench = Bench::new();
	let gone = bench.fresh_coin(2);
	let assets = RecordAssets { inputs: vec![gone], outputs: vec![bench.fresh_coin(2)] };
	let params = RecordParams::unbuilt(Call::Transfer, Retry::Never);
	let transfer = bench.register(1, assets, params);

	assert!(is_given_up(&bench.answer(transfer)));
}

/// The layer can never spend such a coin, so its claim does not hold the payment
/// open until the deadline.
#[test]
fn a_coin_of_another_instance_ends_its_claim_at_once() {
	let bench = Bench::new();
	let (claim, coin) = bench.claim(1);
	let input = Asset::PeerCoin(coin.account());
	bench.observe(input, ReadOutcome::Coin(CoinRead::OtherInstance));

	assert!(is_given_up(&bench.answer(claim)));
}

/// A window that is cut short near the deadline is over before the transaction
/// reaches a block, because it starts at the finalized block and the best block
/// is several blocks ahead.
#[test]
fn a_late_transaction_gets_the_full_validity_window() {
	let bench = Bench::new();
	let (claim, coin) = bench.claim(1);
	bench.put_coin(coin.account(), chain_coin());
	bench.observe(Asset::PeerCoin(coin.account()), coin_read(2));
	let period = |answer| match answer {
		Preparation::Ready { extrinsic, .. } => extrinsic.mortality.period(),
		other => panic!("the claim is built: {other:?}"),
	};

	bench.set_clock(DEADLINE - 1);
	assert_eq!(period(bench.answer(claim)), 64);
	bench.set_clock(DEADLINE + 1_000);
	assert_eq!(period(bench.answer(claim)), 64);
}

/// Until the commit the payee has no keys and the payer can take the payment
/// back. The payment then starts at once when the commit names it.
#[test]
fn an_uncommitted_payment_waits_for_its_commit() {
	let bench = Bench::new();
	let output = bench.fresh_coin(2);
	let assets = RecordAssets { inputs: vec![bench.wallet.coin(2)], outputs: vec![output] };
	let payment = bench.register(1, assets, until_deadline(Call::Transfer));
	let mark = move |tx: &rusqlite::Transaction<'_>| mark_disclosed(tx, &[output]);
	block_on(bench.wallet.db.write(mark)).unwrap().unwrap();

	let commit = CoinageWaitTag::Commit(OpKey::own([1; 32]));
	assert_eq!(bench.answer(payment), waits_for(commit));
	let commit = move |tx: &rusqlite::Transaction<'_>| ledger::commit_marks(tx, &[output]);
	block_on(bench.wallet.db.write(commit)).unwrap();
	assert!(is_built(&bench.answer(payment)));
}

#[test]
fn a_cancelled_transaction_ends_although_its_coin_is_there() {
	let bench = Bench::new();
	let assets =
		RecordAssets { inputs: vec![bench.wallet.coin(2)], outputs: vec![bench.fresh_coin(2)] };
	begin(&bench, 1, OpKind::Rebalance);
	let transfer = bench.register(1, assets, until_deadline(Call::Transfer));
	let release =
		|tx: &rusqlite::Transaction<'_>| operation::record_release(tx, &OpKey::own([1; 32]));
	block_on(bench.wallet.db.write(release)).unwrap();

	assert!(is_given_up(&bench.answer(transfer)));
}

/// The first token was used by an attempt that failed on chain. With the same
/// token again, every later attempt would be refused.
#[test]
fn a_failed_unload_is_built_until_its_deadline() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	let first = bench.answer(unload);
	assert_eq!(picked_token(&first), UnloadToken::Picked(token(0)));

	bench
		.chain
		.consumed_tokens
		.lock()
		.insert((token(0).period, bench.person.token_alias(token(0))));
	let second = bench.answer(unload);
	assert_eq!(picked_token(&second), UnloadToken::Picked(token(1)));

	let policy = CoinagePolicy::new(Arc::new(bench.deps()));
	let is_retried = || {
		let Preparation::Ready { params: Some(params), .. } = &first else { panic!("built") };
		let failure = crate::durable::VerdictFailureKind::DispatchFailed;
		policy.can_retry(&completion::sent(unload), params, failure)
	};
	bench.set_clock(DEADLINE);
	assert!(is_retried());
	bench.set_clock(DEADLINE + 1);
	assert!(!is_retried());
}

/// The chain accepts each token once, so the second unload would fail.
#[test]
fn two_unloads_of_one_batch_pick_different_tokens() {
	let bench = Bench::new();
	let unloads = [bench.unload(1).0, bench.unload(2).0];
	let answers = bench.answers(&unloads);

	assert_eq!(picked_token(&answers[0]), UnloadToken::Picked(token(0)));
	assert_eq!(picked_token(&answers[1]), UnloadToken::Picked(token(1)));
}

/// A sent attempt may still land, so its token is taken although the chain does
/// not list it yet.
#[test]
fn an_unload_does_not_pick_the_token_of_a_sent_one() {
	let bench = Bench::new();
	let entry = bench.wallet.entry(ENTRY_EXPONENT, RING);
	let sent = RecordAssets { inputs: vec![entry], outputs: vec![bench.fresh_coin(3)] };
	let params = until_deadline(Call::UnloadToCoins);
	let picked = RecordParams { token: UnloadToken::Picked(token(0)), ..params };
	let sent = bench.register(8, sent, picked);
	set_status(&bench.wallet.db, sent, "PENDING", None);
	let (unload, _) = bench.unload(1);

	assert_eq!(picked_token(&bench.answer(unload)), UnloadToken::Picked(token(1)));
}

/// Tokens come back with the next period, so the unload does not end although
/// its deadline has passed.
#[test]
fn an_unload_without_a_free_token_waits() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	let used = (0..20).map(|slot| (token(slot).period, bench.person.token_alias(token(slot))));
	bench.chain.consumed_tokens.lock().extend(used);
	bench.set_clock(DEADLINE + 1);

	assert_eq!(bench.answer(unload), asks_again());
}

/// The chain checks the alias only when it dispatches the unload. An attempt
/// would then fail and still use up a free token.
#[test]
fn an_unload_waits_until_its_deadline_once_an_alias_is_unloaded() {
	let bench = Bench::new();
	let (unload, entry) = bench.unload(1);
	bench.set_alias(entry, AliasState::Unloaded);

	assert_eq!(bench.answer(unload), waits_for(CoinageWaitTag::Input(entry)));
	bench.set_clock(DEADLINE + 1);
	assert!(is_given_up(&bench.answer(unload)));
}

#[test]
fn an_unload_waits_past_its_deadline_while_an_alias_is_locked() {
	let bench = Bench::new();
	let (unload, entry) = bench.unload(1);
	bench.set_alias(entry, AliasState::Locked(DEADLINE + 60));

	assert_eq!(bench.answer(unload), waits_for(CoinageWaitTag::Input(entry)));
	bench.set_clock(DEADLINE + 1);
	assert_eq!(bench.answer(unload), waits_for(CoinageWaitTag::Input(entry)));
	bench.set_clock(DEADLINE + 60);
	assert!(is_built(&bench.answer(unload)));
}

/// An entry that was in a ring before leaves it when its member is suspended. No
/// proof can be made for it, so the payment would never end.
#[test]
fn an_unload_ends_at_its_deadline_when_its_voucher_is_in_no_ring() {
	let ends_with = |inclusion| {
		let bench = Bench::new();
		let (unload, entry) = bench.unload(1);
		bench.place(entry, inclusion);
		let before = bench.answer(unload);
		bench.set_clock(DEADLINE + 1);
		(before == waits_for(CoinageWaitTag::Input(entry)), is_given_up(&bench.answer(unload)))
	};
	assert_eq!(ends_with(MemberInclusion::Onboarding), (true, true));
	assert_eq!(ends_with(MemberInclusion::Suspended), (true, true));
}

/// The root of the ring is built later than the key is placed, and nothing can be
/// proved before that. The entry is there, so the unload does not end.
#[test]
fn an_unload_waits_for_the_root_of_its_ring() {
	let bench = Bench::new();
	let (unload, entry) = bench.unload(1);
	bench.place(entry, in_ring(RING, 10));
	bench.set_clock(DEADLINE + 1);

	assert_eq!(bench.answer(unload), waits_for(CoinageWaitTag::Input(entry)));
}

/// One unload proves all its entries in one ring. When one of them was moved to
/// another ring, the unload would wait for ever and hold both.
#[test]
fn an_unload_ends_at_its_deadline_when_its_entries_are_in_different_rings() {
	let bench = Bench::new();
	let entries = [(); 2].map(|()| bench.wallet.entry(ENTRY_EXPONENT, RING));
	bench.place(entries[0], in_ring(RING, 1));
	bench.place(entries[1], in_ring(RING + 1, 2));
	let assets = RecordAssets { inputs: entries.to_vec(), outputs: vec![bench.fresh_coin(4)] };
	let unload = bench.register(1, assets, until_deadline(Call::UnloadToCoins));

	assert_eq!(bench.answer(unload), waits_for(CoinageWaitTag::Input(entries[1])));
	bench.set_clock(DEADLINE + 1);
	assert!(is_given_up(&bench.answer(unload)));
}

/// The unload would hold the entry until its ring is gone, and the value with it.
/// The rescue itself has to be built then.
#[test]
fn a_waiting_unload_leaves_an_entry_of_an_ending_ring_to_the_rescue() {
	let bench = Bench::new();
	let margin = chain_params().config().rescue_margin.as_secs();
	let ending_at = |expiry| {
		let place = ledger::EntryOnChain { expires_at: Some(expiry), ..place_in_ring(RING) };
		ReadOutcome::Entry(EntryRead::Included(place))
	};
	let (unload, entry) = bench.unload(1);
	bench.observe(entry, ending_at(NOW + margin + 1));
	assert!(is_built(&bench.answer(unload)));
	bench.observe(entry, ending_at(NOW + margin));
	assert!(is_given_up(&bench.answer(unload)));

	let (rescue, entry) = bench.unload(2);
	begin(&bench, 2, OpKind::Rescue);
	bench.observe(entry, ending_at(NOW + margin));
	assert!(is_built(&bench.answer(rescue)));
}

/// The account that pays for the top-ups here.
fn payer() -> KeypairFunding {
	let seed = schnorrkel::MiniSecretKey::from_bytes(&[8; 32]).unwrap();
	KeypairFunding(seed.expand_to_keypair(schnorrkel::ExpansionMode::Ed25519))
}

/// A load of one entry of exponent 3, paid by [`payer`], as the operation `id`.
fn load(bench: &Bench, id: u8) -> DurableTxId {
	use crate::coinage::assembly::Funding;
	let exponents = [Exponent::new(3).unwrap()];
	let allocate = move |tx: &rusqlite::Transaction<'_>| {
		ledger::allocate(tx, PurseId::MAIN, AssetKind::Entry, &exponents)
	};
	let outputs = block_on(bench.wallet.db.write(allocate)).unwrap();
	let assets = RecordAssets { inputs: Vec::new(), outputs };
	bench.register(id, assets, until_deadline(Call::Load(payer().account())))
}

/// Hands the layer the capability to sign for the operation `id`.
fn fund(bench: &Bench, id: u8) {
	let key = OpKey::own([id; 32]);
	bench.running.update(|state| {
		state.funding.insert(key, Arc::new(payer()));
	});
}

/// After a restart nobody has handed the capability in again yet. The top-up goes
/// on once somebody does, and ends at its deadline otherwise.
#[test]
fn a_load_waits_for_the_signer_and_the_funds_of_its_payer() {
	use crate::coinage::assembly::Funding;
	let bench = Bench::new();
	let load = load(&bench, 1);
	let set_funds = |funds| bench.chain.funds.lock().insert(payer().account(), funds);
	set_funds(8 * 10_000);
	assert_eq!(bench.answer(load), asks_again());

	fund(&bench, 1);
	set_funds(8 * 10_000 - 1);
	assert_eq!(bench.answer(load), asks_again());
	set_funds(8 * 10_000);
	assert!(is_built(&bench.answer(load)));
	bench.set_clock(DEADLINE + 1);
	assert!(is_given_up(&bench.answer(load)));
}

/// Both loads would be signed with the same nonce, and only one could land.
#[test]
fn a_load_waits_until_the_earlier_one_of_its_payer_is_final() {
	use crate::coinage::assembly::Funding;
	let bench = Bench::new();
	bench.chain.funds.lock().insert(payer().account(), u128::MAX);
	let loads = [load(&bench, 1), load(&bench, 2)];
	fund(&bench, 1);
	fund(&bench, 2);
	let answers = bench.answers(&loads);
	assert!(is_built(&answers[0]));
	assert_eq!(answers[1], asks_again());

	set_status(&bench.wallet.db, loads[0], "PENDING_SUCCESS", None);
	assert_eq!(bench.answer(loads[1]), asks_again());
	set_status(&bench.wallet.db, loads[0], "FINALIZED_SUCCESS", None);
	assert!(is_built(&bench.answer(loads[1])));
}

/// A proof takes a second or more on a phone. One after the other, the last
/// payment of a batch would wait for all the others.
#[test]
fn the_builds_of_a_batch_run_side_by_side() {
	let bench = Bench::new();
	let claims = [bench.claim(1), bench.claim(2)];
	for (_, coin) in &claims {
		bench.observe(Asset::PeerCoin(coin.account()), coin_read(2));
	}
	let started = Arc::new(AtomicUsize::new(0));
	let counter = started.clone();
	let spawner = Spawner::with_test_scheduler(move |task| {
		let counter = counter.clone();
		std::thread::spawn(move || {
			counter.fetch_add(1, Ordering::SeqCst);
			let both_started = || counter.load(Ordering::SeqCst) == 2;
			crate::test_support::wait_until(both_started, "the second build starts meanwhile");
			block_on(task);
		});
	});
	let deps = CoinageDeps { spawner, ..bench.deps() };

	let answers = bench.answers_of(deps, &claims.map(|(claim, _)| claim));

	assert!(answers.iter().all(is_built), "each build waited for the other to start");
}

/// Only registration writes the parameters, so a record without readable ones can
/// never be built. It must not hold up the rest of its batch.
#[test]
fn a_record_whose_parameters_do_not_decode_ends() {
	let bench = Bench::new();
	let (claim, _) = bench.claim(1);
	let plan = SubmissionPlan { params: PolicyParams(vec![0xff]) };
	let unreadable = DeferredDurableTx { plan, ..bench.waiting(claim) };
	let policy = CoinagePolicy::new(Arc::new(bench.deps()));
	let answers = block_on(policy.prepare(&[unreadable])).unwrap();

	assert!(is_given_up(&answers[&claim]));
}

/// The deadline of a transfer that is built from the ledger alone comes from its
/// stored parameters, so they must reach the attempt unchanged.
#[test]
fn an_attempt_keeps_the_call_and_the_deadline_of_its_record() {
	let bench = Bench::new();
	let (claim, coin) = bench.claim(1);
	bench.observe(Asset::PeerCoin(coin.account()), coin_read(2));

	let Preparation::Ready { params, .. } = bench.answer(claim) else { panic!("built") };

	assert_eq!(params, Some(until_deadline(Call::Transfer).to_params()));
}
