//! When a waiting load of a top-up is built, waits and ends.

use parity_scale_codec::{Compact, Encode};
use subxt::ext::frame_decode::extrinsics::decode_extrinsic;

use super::*;
use crate::coinage::{
	assembly::{KeypairTopUpSigner, TopUpSigner},
	testing::{mint, people_metadata, set_status},
};

/// The account that pays for the top-ups here.
fn payer() -> KeypairTopUpSigner {
	signer_from_seed(8)
}

/// Another account that pays for top-ups.
fn other_payer() -> KeypairTopUpSigner {
	signer_from_seed(9)
}

fn signer_from_seed(seed: u8) -> KeypairTopUpSigner {
	let seed = schnorrkel::MiniSecretKey::from_bytes(&[seed; 32]).unwrap();
	KeypairTopUpSigner::new(seed.expand_to_keypair(schnorrkel::ExpansionMode::Ed25519))
}

/// A load of one entry of exponent 3, paid by [`payer`], as the operation `id`.
fn load(bench: &Bench, id: u8) -> DurableTxId {
	load_with_retry(bench, id, Retry::Until(DEADLINE))
}

fn load_with_retry(bench: &Bench, id: u8, retry: Retry) -> DurableTxId {
	let output = allocate_asset(&bench.wallet.db, AssetKind::Entry, 3);
	bench.register(id, mint(output), RecordParams::unbuilt(Call::Load(payer().account()), retry))
}

/// Hands the layer the capability to sign for the operation `id`.
fn fund(bench: &Bench, id: u8) {
	let key = OpKey::own([id; 32]);
	bench.layer_state.update(|state| {
		state.top_up_signers.insert(key, Arc::new(payer()));
	});
}

/// After a restart nobody has handed the capability in again yet. The top-up goes
/// on once somebody does, and ends at its deadline otherwise.
#[test]
fn a_load_waits_for_the_signer_and_the_funds_of_its_payer() {
	let bench = Bench::new();
	let load = load(&bench, 1);
	let set_funds = |funds| bench.chain.best_state.funds.lock().insert(payer().account().0, funds);
	set_funds(8 * 10_000);
	assert_eq!(bench.answer(load), Preparation::ask_again());

	fund(&bench, 1);
	set_funds(8 * 10_000 - 1);
	assert_eq!(bench.answer(load), Preparation::ask_again());
	set_funds(8 * 10_000);
	assert!(is_built(&bench.answer(load)));
	bench.set_clock(DEADLINE + 1);
	assert!(is_given_up(&bench.answer(load)));
}

/// A light client shows an old block at first. A coin may have landed after that block, but a
/// load must not charge its payer once the top-up has ended.
#[test]
fn a_load_past_its_deadline_ends_also_when_the_node_shows_an_old_block() {
	let bench = Bench::new();
	bench.chain.best_state.funds.lock().insert(payer().account().0, u128::MAX);
	let load = load(&bench, 1);
	fund(&bench, 1);
	bench.set_clock(DEADLINE + 1);
	*bench.chain.time.lock() = Some(DEADLINE);

	assert!(is_given_up(&bench.answer(load)));
}

/// Both loads would be signed with the same nonce, and only one could land.
#[test]
fn a_load_waits_until_the_earlier_one_of_its_payer_is_final() {
	let bench = Bench::new();
	bench.chain.best_state.funds.lock().insert(payer().account().0, u128::MAX);
	let loads = [load(&bench, 1), load(&bench, 2)];
	fund(&bench, 1);
	fund(&bench, 2);
	let answers = bench.answers(&loads);
	assert!(is_built(&answers[0]));
	assert_eq!(answers[1], Preparation::ask_again());

	set_status(&bench.wallet.db, loads[0], "PENDING_SUCCESS", None);
	assert_eq!(bench.answer(loads[1]), Preparation::ask_again());
	set_status(&bench.wallet.db, loads[0], "FINALIZED_SUCCESS", None);
	assert!(is_built(&bench.answer(loads[1])));
}

/// A top-up that has ended must not take money from its payer, so the window of a
/// load ends before the deadline. An era is never shorter than 4 blocks.
#[test]
fn the_window_of_a_load_ends_before_its_deadline() {
	let bench = Bench::new();
	bench.chain.best_state.funds.lock().insert(payer().account().0, u128::MAX);
	let load = load(&bench, 1);
	fund(&bench, 1);
	let period_with_time_left = |seconds: u64| {
		bench.set_clock(DEADLINE - seconds);
		match bench.answer(load) {
			Preparation::Ready { extrinsic, .. } => extrinsic.mortality.period(),
			other => panic!("the load is built: {other:?}"),
		}
	};

	assert_eq!(period_with_time_left(256), 128);
	assert_eq!(period_with_time_left(255), 64);
	assert_eq!(period_with_time_left(40), 16);
	assert_eq!(period_with_time_left(0), 4);
}

/// A load has no input that could be absent, so its payer decides at the first
/// look. The load is built when the payer can pay, although it has no deadline
/// that is still to come.
#[test]
fn a_load_that_never_retries_is_built_or_ends_at_the_first_look() {
	let bench = Bench::new();
	let load = load_with_retry(&bench, 1, Retry::Never);
	fund(&bench, 1);
	assert!(is_given_up(&bench.answer(load)));

	bench.chain.best_state.funds.lock().insert(payer().account().0, u128::MAX);
	let Preparation::Ready { extrinsic, .. } = bench.answer(load) else { panic!("built") };
	assert_eq!(extrinsic.mortality.period(), 128);
}

/// The nonce and the balance change with each load. The finalized block is seconds
/// old, so a load that was built from it would be refused.
#[test]
fn a_load_takes_the_balance_and_the_nonce_from_the_best_block() {
	let bench = Bench::new();
	bench.chain.split_finalized_state();
	bench.chain.best_state.funds.lock().insert(payer().account().0, u128::MAX);
	bench.chain.best_state.nonces.lock().insert(payer().account().0, 7);
	let load = load(&bench, 1);
	fund(&bench, 1);

	let answer = bench.answer(load);

	let metadata = people_metadata();
	let bytes = attempt(&answer).extrinsic.bytes();
	let decoded = decode_extrinsic(&mut &bytes[..], &metadata, metadata.types()).unwrap();
	let extensions = decoded.transaction_extension_payload().unwrap();
	let nonce = extensions.iter().find(|extension| extension.name() == "CheckNonce").unwrap();
	assert_eq!(bytes[nonce.range()], Compact(7u32).encode());
}

/// A slow top-up from one account must not hold up those from others. Each account has its
/// own nonce.
#[test]
fn loads_of_different_payers_do_not_wait_for_each_other() {
	let bench = Bench::new();
	let other = other_payer();
	for account in [payer().account(), other.account()] {
		bench.chain.best_state.funds.lock().insert(account.0, u128::MAX);
	}
	let first = load(&bench, 1);
	let output = allocate_asset(&bench.wallet.db, AssetKind::Entry, 3);
	let second = bench.register(2, mint(output), until_deadline(Call::Load(other.account())));
	fund(&bench, 1);
	bench.layer_state.update(|state| {
		state.top_up_signers.insert(OpKey::own([2; 32]), Arc::new(other_payer()));
	});

	let answers = bench.answers(&[first, second]);

	assert!(is_built(&answers[0]));
	assert!(is_built(&answers[1]));
}

/// The first load has failed for good, so its nonce is free again.
#[test]
fn a_load_is_built_once_the_earlier_one_of_its_payer_has_failed() {
	let bench = Bench::new();
	bench.chain.best_state.funds.lock().insert(payer().account().0, u128::MAX);
	let loads = [load(&bench, 1), load(&bench, 2)];
	fund(&bench, 2);

	set_status(&bench.wallet.db, loads[0], "FAILURE", Some("ABANDONED"));

	assert!(is_built(&bench.answer(loads[1])));
}

/// The proofs of other transactions can take until after the deadline. A load that is sent
/// then could still charge the account for a top-up that has ended.
#[test]
fn a_load_is_not_built_once_its_deadline_has_passed_during_the_round() {
	let bench = Bench::new();
	bench.chain.best_state.funds.lock().insert(payer().account().0, u128::MAX);
	let load = load(&bench, 1);
	fund(&bench, 1);
	bench.set_clock(DEADLINE);
	assert!(is_built(&bench.answer(load)));
	let clock = bench.clock.clone();
	let second_passes = move || {
		clock.fetch_add(1, Ordering::SeqCst);
	};
	let deps = CoinageDeps { spawner: spawner_calling(second_passes), ..bench.deps() };

	assert_eq!(bench.answers_with_deps(deps, &[load]), [Preparation::ask_again()]);
	assert!(is_given_up(&bench.answer(load)), "the next round ends it");
}
