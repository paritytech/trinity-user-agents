//! When a waiting transaction is built, keeps waiting and ends.

use std::sync::atomic::AtomicUsize;

use parity_scale_codec::Encode;
use subxt::ext::frame_decode::extrinsics::decode_extrinsic;

use super::*;
use crate::{
	chain::HashAndNumber,
	coinage::{
		Exponent,
		ledger::{AssetRecord, BlockReads, mark_disclosed},
		testing::{mint, people_metadata, present_coin, register_with_status},
	},
};

#[test]
fn nothing_is_built_before_the_layer_started_or_while_the_runtime_check_fails() {
	let bench = Bench::new();
	let (claim, coin) = bench.claim(1);
	bench.put_coin(coin.account(), chain_coin());
	bench.observe_coin(Asset::PeerCoin(coin.account()), present_coin(2, 0, None));
	let not_started = CoinageDeps { layer_state: SharedLayerState::new(), ..bench.deps() };

	assert_eq!(bench.answers_with_deps(not_started, &[claim]), [asks_again()]);
	bench.layer_state.update(|state| state.check_failed = true);
	assert_eq!(bench.answer(claim), asks_again());
	bench.layer_state.update(|state| state.check_failed = false);
	assert!(is_built(&bench.answer(claim)));
}

/// Until the installation is in the registry, value placed under it could
/// be found only through this store, so nothing is built.
#[test]
fn nothing_is_built_before_the_installation_is_registered() {
	let bench = Bench::over(TestWallet::new(PrivacyPolicy::fastest()));
	let (claim, coin) = bench.claim(1);
	bench.observe_coin(Asset::PeerCoin(coin.account()), present_coin(2, 0, None));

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
	bench.observe_coin(Asset::PeerCoin(coin.account()), present_coin(2, 0, None));
	let deps = CoinageDeps { registry_contract: None, ..bench.deps() };

	assert!(is_built(&bench.answers_with_deps(deps, &[claim])[0]));
}

/// The coin is not on the chain of a node that still syncs. After the deadline
/// that would end the claim, although the coin is there.
#[test]
fn a_node_that_is_behind_decides_nothing() {
	let bench = Bench::new();
	let (claim, _) = bench.claim(1);
	bench.set_clock(DEADLINE + 1);
	*bench.chain.best.lock() = Some(10);
	let seen_finalized = BlockReads {
		at: HashAndNumber { number: 13, hash: Default::default() },
		finalized: 11,
		run: stack_run(),
		coins: HashMap::new(),
		entries: HashMap::new(),
	};
	let observe = move |tx: &rusqlite::Transaction<'_>| {
		ledger::record_observations(tx, &seen_finalized, NOW, 255)
	};
	block_on(bench.wallet.db.write(observe)).unwrap();

	assert_eq!(bench.answer(claim), asks_again());
	*bench.chain.best.lock() = Some(11);
	assert!(is_given_up(&bench.answer(claim)));
}

/// A light client starts at the last block it knew, and a device clock can jump
/// ahead. In both cases the coin may have landed in time, in a block that the node
/// has not shown yet.
#[test]
fn a_block_from_before_the_deadline_does_not_end_a_claim() {
	let bench = Bench::new();
	let (claim, coin) = bench.claim(1);
	bench.set_clock(DEADLINE + 1);
	*bench.chain.time.lock() = Some(DEADLINE);

	let input = Asset::PeerCoin(coin.account());
	assert_eq!(bench.answer(claim), waits_for(CoinageWaitTag::Input(input)));
	*bench.chain.time.lock() = Some(DEADLINE + 1);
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

	bench.observe_coin(input, CoinRead::Absent);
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
	bench.observe_coin(input, CoinRead::Absent);
	bench.put_coin(coin.account(), chain_coin());
	bench.set_clock(DEADLINE + 1_000);

	bench.chain.failing.store(true, Ordering::SeqCst);
	assert_eq!(bench.answer(claim), waits_for(CoinageWaitTag::Input(input)));
	bench.chain.failing.store(false, Ordering::SeqCst);
	assert!(is_built(&bench.answer(claim)));
}

/// Nobody had seen the coin when the claim was registered, so its output has no value yet.
/// Without one the claim would never be built. The value has to be in the ledger before the
/// attempt is sent, or the received coin would be missing from the balance.
#[test]
fn a_claim_stores_the_value_of_a_coin_that_nobody_had_seen_before_it_is_built() {
	let bench = Bench::new();
	let output = output_without_a_value(&bench);
	let (claim, coin) = bench.claim_into(1, output);
	assert_eq!(bench.answer(claim), waits_for_coin(&coin));
	assert_eq!(bench.wallet.view().asset(&output), None);

	bench.observe_coin(Asset::PeerCoin(coin.account()), present_coin(2, 0, None));

	assert!(is_built(&bench.answer(claim)));
	let received = AssetRecord { asset: output, exponent: Exponent::new(2).unwrap() };
	assert_eq!(bench.wallet.view().asset(&output), Some(&received));
}

/// The same when the coin landed while the app was closed. The value comes from the block
/// that the policy reads itself then, because no observation shows the coin.
#[test]
fn a_claim_past_its_deadline_stores_the_value_that_the_best_block_shows() {
	let bench = Bench::new();
	let output = output_without_a_value(&bench);
	let (claim, coin) = bench.claim_into(1, output);
	bench.put_coin(coin.account(), chain_coin());
	bench.set_clock(DEADLINE + 1_000);

	assert!(is_built(&bench.answer(claim)));
	let received = AssetRecord { asset: output, exponent: Exponent::new(2).unwrap() };
	assert_eq!(bench.wallet.view().asset(&output), Some(&received));
}

/// A fresh coin for the claim of a peer's coin that nobody has seen, so its value is not
/// known.
fn output_without_a_value(bench: &Bench) -> Asset {
	let allocate = |tx: &rusqlite::Transaction<'_>| {
		ledger::allocate(tx, PurseId::MAIN, AssetKind::Coin, &[None])
	};
	block_on(bench.wallet.db.write(allocate)).unwrap()[0]
}

/// The change of a payment is one of the outputs. An attempt that left it out would lose it.
#[test]
fn a_split_is_built_with_all_the_outputs_it_was_registered_with() {
	let bench = Bench::new();
	let halves = [(); 2].map(|()| bench.fresh_coin(1));
	let assets = RecordAssets { inputs: vec![bench.wallet.add_coin(2)], outputs: halves.to_vec() };
	let split = bench.register(1, assets, until_deadline(Call::Split));

	let answer = bench.answer(split);

	let accounts = halves.map(|coin| asset_keys().coin_account(&coin).unwrap());
	assert_eq!(call_arguments(&answer), vec![(1i8, accounts.to_vec())].encode());
}

/// The encoded arguments of the call that the attempt `answer` makes.
fn call_arguments(answer: &Preparation) -> Vec<u8> {
	let metadata = people_metadata();
	let bytes = attempt(answer).extrinsic.bytes();
	let decoded = decode_extrinsic(&mut &bytes[..], &metadata, metadata.types()).unwrap();
	bytes[decoded.call_data_args_range()].to_vec()
}

/// The value was stored from the coin that the claim names. A node that shows another one
/// later must not change the balance.
#[test]
fn a_claim_does_not_change_a_value_that_is_stored() {
	let bench = Bench::new();
	let output = bench.fresh_coin(5);
	let (claim, coin) = bench.claim_into(1, output);
	bench.observe_coin(Asset::PeerCoin(coin.account()), present_coin(2, 0, None));

	assert!(is_built(&bench.answer(claim)));
	let stored = bench.wallet.view().asset(&output).map(|record| record.exponent);
	assert_eq!(stored, Exponent::new(5));
}

fn waits_for_coin(coin: &PeerCoin) -> Preparation {
	waits_for(CoinageWaitTag::Input(Asset::PeerCoin(coin.account())))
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
	bench.observe_coin(Asset::PeerCoin(account), present_coin(2, 0, None));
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
	bench.observe_coin(input, CoinRead::OtherInstance);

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
	bench.observe_coin(Asset::PeerCoin(coin.account()), present_coin(2, 0, None));

	bench.set_clock(DEADLINE - 1);
	assert_eq!(attempt(&bench.answer(claim)).mortality.period(), 128);
	bench.set_clock(DEADLINE + 1_000);
	assert_eq!(attempt(&bench.answer(claim)).mortality.period(), 128);
}

/// Until the commit the payee has no keys and the payer can take the payment
/// back. The payment then starts at once when the commit names it.
#[test]
fn an_uncommitted_payment_waits_for_its_commit() {
	let bench = Bench::new();
	let output = bench.fresh_coin(2);
	let assets = RecordAssets { inputs: vec![bench.wallet.add_coin(2)], outputs: vec![output] };
	let payment = bench.register(1, assets, until_deadline(Call::Transfer));
	let mark = move |tx: &rusqlite::Transaction<'_>| mark_disclosed(tx, &[output]);
	block_on(bench.wallet.db.write_interactive(mark)).unwrap();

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
		RecordAssets { inputs: vec![bench.wallet.add_coin(2)], outputs: vec![bench.fresh_coin(2)] };
	bench.begin(1, OpKind::Rebalance);
	let transfer = bench.register(1, assets, until_deadline(Call::Transfer));
	let release =
		|tx: &rusqlite::Transaction<'_>| operation::record_release(tx, &OpKey::own([1; 32]));
	block_on(bench.wallet.db.write(release)).unwrap();

	assert!(is_given_up(&bench.answer(transfer)));
}

/// The proofs of an unload keep a core busy for a long time. One after the other, the
/// last payment of a batch would wait for all the others.
#[test]
fn the_builds_of_a_batch_run_side_by_side() {
	let bench = Bench::new();
	let claims = [bench.claim(1), bench.claim(2)];
	for (_, coin) in &claims {
		bench.observe_coin(Asset::PeerCoin(coin.account()), present_coin(2, 0, None));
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

	let answers = bench.answers_with_deps(deps, &claims.map(|(claim, _)| claim));

	assert!(answers.iter().all(is_built), "each build waited for the other to start");
}

/// A spawner that runs one build after the other, and calls `before_build` before
/// each.
fn spawner_calling(before_build: impl Fn() + Send + Sync + 'static) -> Spawner {
	let before_build = Arc::new(before_build);
	Spawner::with_test_scheduler(move |task| {
		let before_build = before_build.clone();
		let build = std::thread::spawn(move || {
			before_build();
			block_on(task);
		});
		build.join().expect("the build does not panic");
	})
}

/// One unload can need 64 proofs. A transaction that is built after them would have
/// lost that time if its window had started with the batch.
#[test]
fn each_build_of_a_batch_starts_its_own_window() {
	let bench = Bench::new();
	let claims = [bench.claim(1), bench.claim(2)];
	for (_, coin) in &claims {
		bench.observe_coin(Asset::PeerCoin(coin.account()), present_coin(2, 0, None));
	}
	let chain = bench.chain.clone();
	let finalize_block = move || {
		let mut finalized = chain.finalized.lock();
		*finalized = Some(finalized.unwrap_or(20) + 1);
	};
	let deps = CoinageDeps { spawner: spawner_calling(finalize_block), ..bench.deps() };

	let answers = bench.answers_with_deps(deps, &claims.map(|(claim, _)| claim));

	let births = answers.iter().map(|answer| attempt(answer).mortality.birth().number);
	assert_eq!(births.collect::<Vec<_>>(), [21, 22]);
}

/// The results of a round are sent together. With too many unloads in one round,
/// the first ones would be too old when the last one is ready, in every round.
#[test]
fn a_round_that_takes_long_leaves_the_rest_for_the_next_one() {
	let bench = Bench::new();
	let claims = [bench.claim(1), bench.claim(2)];
	for (_, coin) in &claims {
		bench.observe_coin(Asset::PeerCoin(coin.account()), present_coin(2, 0, None));
	}
	let answers_when_a_build_takes = |seconds| {
		let clock = bench.clock.clone();
		let spawner = spawner_calling(move || {
			clock.fetch_add(seconds, Ordering::SeqCst);
		});
		let deps = CoinageDeps { spawner, ..bench.deps() };
		bench.answers_with_deps(deps, &[claims[0].0, claims[1].0])
	};

	let quick = answers_when_a_build_takes(30);
	assert!(is_built(&quick[1]));
	let slow = answers_when_a_build_takes(31);
	assert!(is_built(&slow[0]));
	assert_eq!(slow[1], asks_again());
}

/// The user cancels while the proofs are made. The transaction was not sent yet, so
/// it must not be.
#[test]
fn a_transaction_that_is_cancelled_during_its_build_ends() {
	let bench = Bench::new();
	let assets =
		RecordAssets { inputs: vec![bench.wallet.add_coin(2)], outputs: vec![bench.fresh_coin(2)] };
	bench.begin(1, OpKind::Rebalance);
	let transfer = bench.register(1, assets, until_deadline(Call::Transfer));
	let store = bench.wallet.db.clone();
	let cancel = move || {
		let release =
			|tx: &rusqlite::Transaction<'_>| operation::record_release(tx, &OpKey::own([1; 32]));
		block_on(store.write(release)).unwrap();
	};
	let deps = CoinageDeps { spawner: spawner_calling(cancel), ..bench.deps() };

	assert!(is_given_up(&bench.answers_with_deps(deps, &[transfer])[0]));
}

/// The answer after a failure sees only the parameters of the attempt, so they have
/// to say when the minutes of the reclaim started.
#[test]
fn a_reclaim_is_built_with_the_start_of_its_minutes() {
	let stored_retry = |bench: &Bench, id, coin| {
		let assets = RecordAssets { inputs: vec![coin], outputs: vec![bench.fresh_coin(2)] };
		let retry = Retry::AfterMint { from: NOW - 200 };
		let reclaim = bench.register(id, assets, RecordParams::unbuilt(Call::Transfer, retry));
		match bench.answer(reclaim) {
			Preparation::Ready { params: Some(params), .. } => {
				RecordParams::from_params(&params).unwrap().retry()
			},
			other => panic!("the reclaim is built: {other:?}"),
		}
	};
	let bench = Bench::new();
	let seen_after_the_request = bench.wallet.add_coin(2);
	let in_open_mint = bench.wallet.add_coin(2);
	register_with_status(&bench.wallet.db, 8, mint(in_open_mint), "PENDING_SUCCESS", None);

	assert_eq!(
		stored_retry(&bench, 1, seen_after_the_request),
		Retry::AfterMint { from: NOW - 100 }
	);
	assert_eq!(stored_retry(&bench, 2, in_open_mint), Retry::AfterMint { from: NOW });
}

/// Only registration writes the parameters, so a record without readable ones can
/// never be built. It must not hold up the rest of its batch.
#[test]
fn a_record_whose_parameters_do_not_decode_ends() {
	let bench = Bench::new();
	let (claim, _) = bench.claim(1);
	let plan = SubmissionPlan { params: PolicyParams(vec![0xff]) };
	let unreadable = DeferredDurableTx { plan, ..bench.waiting(claim) };
	let policy = CoinageSubmissionPolicy::new(Arc::new(bench.deps()));
	let answers = block_on(policy.prepare(&[unreadable])).unwrap();

	assert!(is_given_up(&answers[&claim]));
}

/// The deadline of a transfer that is built from the ledger alone comes from its
/// stored parameters, so they must reach the attempt unchanged.
#[test]
fn an_attempt_keeps_the_call_and_the_deadline_of_its_record() {
	let bench = Bench::new();
	let (claim, coin) = bench.claim(1);
	bench.observe_coin(Asset::PeerCoin(coin.account()), present_coin(2, 0, None));

	let Preparation::Ready { params, .. } = bench.answer(claim) else { panic!("built") };

	assert_eq!(params, Some(until_deadline(Call::Transfer).to_params()));
}

/// The user cancels a payment that waits. It must not be sent afterwards, also when its coin
/// is there.
#[test]
fn a_transaction_ends_once_the_user_asked_to_cancel_it() {
	let bench = Bench::new();
	let payment = OpKey { scope: b"user".to_vec(), id: [1; 32] };
	let assets =
		RecordAssets { inputs: vec![bench.wallet.add_coin(2)], outputs: vec![bench.fresh_coin(2)] };
	let records = vec![(assets, until_deadline(Call::Transfer).to_params())];
	let begun = payment.clone();
	let begin =
		move |tx: &rusqlite::Transaction<'_>| operation::begin(tx, &begun, OpKind::Rebalance, &[]);
	block_on(bench.wallet.db.write_interactive(begin)).unwrap();
	let engine = unbuilt_engine(bench.wallet.db.clone());
	let transfer = register_records(&engine, &payment, Admission::Ordinary, records).unwrap()[0];
	assert!(is_built(&bench.answer(transfer)));

	let cancel = move |tx: &rusqlite::Transaction<'_>| operation::request_cancel(tx, &payment);
	block_on(bench.wallet.db.write_interactive(cancel)).unwrap();

	assert!(is_given_up(&bench.answer(transfer)));
}
