//! When a waiting unload is built, which token pays for it, and when it ends.

use core::{sync::atomic::AtomicBool, time::Duration};

use subxt::utils::AccountId32;

use super::*;
use crate::{
	coinage::{
		chain::FreeTokenLimits,
		testing::{FINALIZED_HASH, NoPerson, PERSON_RING, entry_in_ring, present_coin, set_status},
		tokens::{MemberTokens, TokenId, UnloadQuota, token_period_number},
	},
	durable::VerdictFailureKind,
	runtime::personhood::PersonhoodCollection,
};

fn token(slot: u32) -> TokenId {
	let period = token_period_number(NOW, &chain_params());
	TokenId::new(PersonhoodCollection::People, period, slot)
}

impl Bench {
	/// Lists `token` as used by the person at the best block.
	fn use_token(&self, token: TokenId) {
		let used = (token.period(), self.person.token_alias(token));
		self.chain.best_state.consumed_tokens.lock().insert(used);
	}
}

/// The first token was used by an attempt that failed on chain. With the same
/// token again, every later attempt would be refused.
#[test]
fn an_unload_that_is_built_again_picks_another_token() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	assert_eq!(picked_token(&bench.answer(unload)), UnloadToken::Picked(token(0)));

	bench.use_token(token(0));

	assert_eq!(picked_token(&bench.answer(unload)), UnloadToken::Picked(token(1)));
}

/// Whoever waited for the payment has given it up at the deadline.
#[test]
fn a_failed_unload_is_built_until_its_deadline() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	let Preparation::Ready { params: Some(params), .. } = bench.answer(unload) else {
		panic!("the unload is built")
	};
	let policy = CoinageSubmissionPolicy::new(Arc::new(bench.deps()), TOKEN_READ_LIMIT);
	let is_retried = || {
		let failure = VerdictFailureKind::DispatchFailed;
		policy.can_retry(&completion::sent(unload), &params, failure)
	};

	bench.set_clock(DEADLINE);
	assert!(is_retried());
	bench.set_clock(DEADLINE + 1);
	assert!(!is_retried());
}

/// The start of the next payment counts the free tokens without a read of the chain. So it
/// has to know which ones the chain showed as used, and which one this round took.
#[test]
fn a_build_leaves_the_tokens_it_read_and_picked_with_the_tracker() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	bench.use_token(token(0));
	let deps = bench.deps();
	let tracker = deps.quota_tracker.clone();

	bench.answers_with_deps(deps, &[unload]);

	let quota = tracker.known_quota(NOW, &chain_params()).expect("the build read the quota");
	let tokens = MemberTokens::new(PERSON_RING, 20, [0, 1].into());
	assert_eq!(quota, UnloadQuota::of_member(token(0).period(), tokens));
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
	let entry = bench.wallet.add_entry(ENTRY_EXPONENT, RING);
	let sent = RecordAssets { inputs: vec![entry], outputs: vec![bench.fresh_coin(3)] };
	let params = until_deadline(Call::UnloadToCoins);
	let picked = params.with_token(UnloadToken::Picked(token(0)));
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
	(0..20).for_each(|slot| bench.use_token(token(slot)));

	bench.set_clock(DEADLINE);
	assert_eq!(bench.answer(unload), Preparation::ask_again());
	bench.set_clock(DEADLINE + 1);
	assert!(is_given_up(&bench.answer(unload)));
}

/// Without a ring that holds the person no token can be used. An unload that
/// waited for one would hold its entries for ever.
#[test]
fn an_unload_of_a_person_in_no_ring_ends_at_its_deadline() {
	let bench = Bench::new();
	*bench.chain.best_state.person.lock() = None;
	let (unload, _) = bench.unload(1);

	assert_eq!(bench.answer(unload), Preparation::ask_again());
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
	let without_keys = bench.deps_with_person(Arc::new(NoPerson));

	assert_eq!(bench.answers_with_deps(without_keys, &[unload]), [Preparation::ask_again()]);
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
fn an_unload_ends_at_its_deadline_when_its_entry_is_in_no_ring() {
	let check_unload_of_entry = |inclusion| {
		let bench = Bench::new();
		let (unload, entry) = bench.unload(1);
		bench.set_inclusion(entry, inclusion);
		assert_eq!(bench.answer(unload), waits_for(CoinageWaitTag::Input(entry)));
		bench.set_clock(DEADLINE + 1);
		assert!(is_given_up(&bench.answer(unload)), "{inclusion:?}");
	};
	check_unload_of_entry(MemberInclusion::Onboarding);
	check_unload_of_entry(MemberInclusion::Suspended);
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
	let entries = [(); 2].map(|()| bench.wallet.add_entry(ENTRY_EXPONENT, RING));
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
		EntryRead::Included(entry)
	};
	let (unload, entry) = bench.unload(1);
	bench.observe_entry(entry, ending_at(NOW + margin + 1));
	assert!(is_built(&bench.answer(unload)));
	bench.observe_entry(entry, ending_at(NOW + margin));
	assert!(is_given_up(&bench.answer(unload)));

	let (rescue, entry) = bench.unload(2);
	bench.begin(2, OpKind::Rescue);
	bench.observe_entry(entry, ending_at(NOW + margin));
	assert!(is_built(&bench.answer(rescue)));
}

/// A transaction names its inputs, so it can be built on a block that a
/// reorganisation may still drop. Its window starts at a block that none can drop.
#[test]
fn an_unload_is_built_from_the_best_block_and_born_at_the_finalized_one() {
	let bench = Bench::new();
	bench.chain.split_finalized_state();
	let (unload, _) = bench.unload(1);
	bench.use_token(token(0));

	let answer = bench.answer(unload);

	assert_eq!(picked_token(&answer), UnloadToken::Picked(token(1)));
	assert_eq!(attempt(&answer).mortality.birth().hash, FINALIZED_HASH);
}

/// The first unload of the round takes the last token. The other one has to say so, and not
/// hold up the first.
#[test]
fn the_last_free_token_pays_for_the_first_unload_of_a_round() {
	let bench = Bench::new();
	*bench.chain.free_tokens.lock() = Some(FreeTokenLimits { people: 1, lite_people: 1 });
	let unloads = [bench.unload(1).0, bench.unload(2).0];

	let answers = bench.answers(&unloads);

	assert_eq!(picked_token(&answers[0]), UnloadToken::Picked(token(0)));
	assert_eq!(answers[1], Preparation::ask_again());
}

/// The clock of the device jumped ahead, or the node still shows old blocks. The tokens of
/// the next day may come in time.
#[test]
fn an_unload_without_a_free_token_does_not_end_while_the_node_shows_an_old_block() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	(0..20).for_each(|slot| bench.use_token(token(slot)));
	bench.set_clock(DEADLINE + 1);
	*bench.chain.time.lock() = Some(DEADLINE);

	assert_eq!(bench.answer(unload), Preparation::ask_again());
	*bench.chain.time.lock() = Some(DEADLINE + 1);
	assert!(is_given_up(&bench.answer(unload)));
}

/// A token is free, only the proof for it cannot be made now. If that read as "no token",
/// the unload would end although it can be paid for.
#[test]
fn an_unload_waits_past_its_deadline_while_the_ring_of_the_person_cannot_be_read() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	bench.set_clock(DEADLINE + 1);
	bench.chain.failing_ring_keys.store(true, Ordering::SeqCst);

	assert_eq!(bench.answer(unload), Preparation::ask_again());
	bench.chain.failing_ring_keys.store(false, Ordering::SeqCst);
	assert!(is_built(&bench.answer(unload)));
}

/// An unload can wait a whole day for a token and is asked about every 30 seconds. Each time
/// the core would load all keys of the ring for nothing.
#[test]
fn the_ring_of_the_person_is_not_read_without_a_free_token() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	(0..20).for_each(|slot| bench.use_token(token(slot)));
	bench.set_clock(DEADLINE + 1);
	bench.chain.failing_ring_keys.store(true, Ordering::SeqCst);

	assert!(is_given_up(&bench.answer(unload)), "a read of the ring would leave it waiting");
}

/// The tokens of a day are gone with the day. A token of the day before would be refused.
#[test]
fn an_unload_that_is_built_the_next_day_picks_a_token_of_that_day() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	bench.use_token(token(0));
	let next_day = NOW + chain_params().token_period().as_secs();
	bench.set_clock(next_day);

	let first_of_next_day = TokenId::new(PersonhoodCollection::People, token(0).period() + 1, 0);
	assert_eq!(picked_token(&bench.answer(unload)), UnloadToken::Picked(first_of_next_day));
}

/// The answers of a round come together. Without a limit a node that does not answer about
/// the tokens, or about the ring that their proofs need, would hold up every received coin.
#[test]
fn a_claim_is_built_although_the_node_does_not_answer_about_the_tokens() {
	let answers_with_silent_node = |silence: fn(&FakeChain) -> &AtomicBool| {
		let bench = Bench::new();
		let (unload, _) = bench.unload(1);
		let (claim, coin) = bench.claim(2);
		bench.observe_coin(Asset::PeerCoin(coin.account()), present_coin(2, 0, None));
		silence(&bench.chain).store(true, Ordering::SeqCst);
		let limit = Duration::from_millis(100);
		let policy = CoinageSubmissionPolicy::new(Arc::new(bench.deps()), limit);
		bench.answers_of(&policy, &[unload, claim])
	};

	for silence in [(|chain| &chain.silent_free_tokens) as fn(&FakeChain) -> &AtomicBool, |chain| {
		&chain.silent_ring_keys
	}] {
		let answers = answers_with_silent_node(silence);
		assert_eq!(answers[0], Preparation::ask_again());
		assert!(is_built(&answers[1]));
	}
}

/// A round decides everything at one block. A new block, or another node that is behind, must
/// not give it the tokens of another one.
#[test]
fn a_round_reads_its_tokens_at_the_block_that_it_decides_at() {
	let bench = Bench::new();
	let (unload, _) = bench.unload(1);
	*bench.chain.best.lock() = Some(12);
	bench.chain.grows_with_each_look.store(true, Ordering::SeqCst);

	assert!(is_built(&bench.answer(unload)));

	assert_eq!(*bench.chain.free_token_reads.lock(), [12]);
}

/// Such an unload can never be built. If it waited, it would hold its entry for ever and
/// count as one that needs a token.
#[test]
fn an_unload_whose_change_is_worth_more_than_its_entry_ends() {
	let bench = Bench::new();
	let entry = bench.wallet.add_entry(ENTRY_EXPONENT, RING);
	bench.set_inclusion(entry, in_ring(RING, 1));
	let change = allocate_asset(&bench.wallet.db, AssetKind::Entry, ENTRY_EXPONENT + 1);
	let assets = RecordAssets { inputs: vec![entry], outputs: vec![change] };
	let pay_out = until_deadline(Call::UnloadToExternal(AccountId32([7; 32])));
	let unload = bench.register(1, assets, pay_out);

	assert!(is_given_up(&bench.answer(unload)));
}
