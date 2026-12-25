//! When a waiting unload is built, which token pays for it, and when it ends (C2
//! invariants 3 and 5).

use super::*;
use crate::{
	coinage::{
		ledger::{EntryRead, TokenId},
		testing::{FINALIZED_HASH, NoPerson, entry_in_ring, set_status},
	},
	runtime::personhood::PersonhoodCollection,
};

fn token(slot: u32) -> TokenId {
	let period = crate::coinage::tokens::token_period_number(NOW, &chain_params());
	TokenId { collection: PersonhoodCollection::People, period, slot }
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
		.best_state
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

/// Tokens come back with the next period. A merchant payment that landed then
/// would be paid twice, because the user has paid in another way meanwhile.
#[test]
fn an_unload_without_a_free_token_ends_at_its_deadline() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	let used = (0..20).map(|slot| (token(slot).period, bench.person.token_alias(token(slot))));
	bench.chain.best_state.consumed_tokens.lock().extend(used);

	bench.set_clock(DEADLINE);
	assert_eq!(bench.answer(unload), asks_again());
	bench.set_clock(DEADLINE + 1);
	assert!(is_given_up(&bench.answer(unload)));
}

/// Without a ring that holds the person no token can be used. An unload that
/// waited for one would hold its entries for ever.
#[test]
fn an_unload_of_a_person_in_no_ring_ends_at_its_deadline() {
	let bench = Bench { person: Arc::new(LonePerson::in_no_ring()), ..Bench::new() };
	let (unload, _) = bench.unload(1);

	assert_eq!(bench.answer(unload), asks_again());
	bench.set_clock(DEADLINE + 1);
	assert!(is_given_up(&bench.answer(unload)));
}

/// The keys of the person come back, for example once the user is signed in. Until
/// then nobody knows whether a token is free.
#[test]
fn an_unload_waits_past_its_deadline_while_the_tokens_cannot_be_read() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	bench.set_clock(DEADLINE + 1);
	let without_keys = CoinageDeps { personhood: Arc::new(NoPerson), ..bench.deps() };

	assert_eq!(bench.answers_with_deps(without_keys, &[unload]), [asks_again()]);
	assert!(is_built(&bench.answer(unload)));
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
		bench.set_inclusion(entry, inclusion);
		let before = bench.answer(unload);
		bench.set_clock(DEADLINE + 1);
		(before == waits_for(CoinageWaitTag::Input(entry)), is_given_up(&bench.answer(unload)))
	};
	assert_eq!(ends_with(MemberInclusion::Onboarding), (true, true));
	assert_eq!(ends_with(MemberInclusion::Suspended), (true, true));
}

/// The root of the ring is built later than the key joins it, and nothing can be
/// proved before that. The entry is there, so the unload does not end.
#[test]
fn an_unload_waits_for_the_root_of_its_ring() {
	let bench = Bench::new();
	let (unload, entry) = bench.unload(1);
	bench.set_inclusion(entry, in_ring(RING, 10));
	bench.set_clock(DEADLINE + 1);

	assert_eq!(bench.answer(unload), waits_for(CoinageWaitTag::Input(entry)));
}

/// One unload proves all its entries in one ring. When one of them was moved to
/// another ring, the unload would wait for ever and hold both.
#[test]
fn an_unload_ends_at_its_deadline_when_its_entries_are_in_different_rings() {
	let bench = Bench::new();
	let entries = [(); 2].map(|()| bench.wallet.entry(ENTRY_EXPONENT, RING));
	bench.set_inclusion(entries[0], in_ring(RING, 1));
	bench.set_inclusion(entries[1], in_ring(RING + 1, 2));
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
		let entry = ledger::EntryOnChain { expires_at: Some(expiry), ..entry_in_ring(RING) };
		ReadOutcome::Entry(EntryRead::Included(entry))
	};
	let (unload, entry) = bench.unload(1);
	bench.observe(entry, ending_at(NOW + margin + 1));
	assert!(is_built(&bench.answer(unload)));
	bench.observe(entry, ending_at(NOW + margin));
	assert!(is_given_up(&bench.answer(unload)));

	let (rescue, entry) = bench.unload(2);
	bench.begin(2, OpKind::Rescue);
	bench.observe(entry, ending_at(NOW + margin));
	assert!(is_built(&bench.answer(rescue)));
}

/// A transaction names its inputs, so it can be built on a block that a
/// reorganisation may still drop. Its window starts at a block that none can drop.
#[test]
fn an_unload_is_built_from_the_best_block_and_born_at_the_finalized_one() {
	let bench = Bench::new();
	bench.chain.split_finalized_state();
	let (unload, _) = bench.unload(1);
	let used = (token(0).period, bench.person.token_alias(token(0)));
	bench.chain.best_state.consumed_tokens.lock().insert(used);

	let answer = bench.answer(unload);

	assert_eq!(picked_token(&answer), UnloadToken::Picked(token(1)));
	assert_eq!(attempt(&answer).mortality.birth().hash, FINALIZED_HASH);
}
