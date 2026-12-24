//! How long a worker waits before asking its policy again.

use core::time::Duration;

use super::{
	super::backoff::{ASK_AGAIN, REBUILD_COOLDOWN},
	*,
};
use crate::durable::{
	engine::verdict::write_verdict,
	model::{VerdictFailureKind, VerdictStatus},
};

/// Waits for the first attempt of row `id` to start, then fails it with a
/// failure the policy retries, which hands it back to the policy. The test
/// writes the verdict in place of the watch, so it also lets go of the
/// transaction as the watch would.
fn hand_back_first_attempt(harness: &DeferredTxHarness, id: DurableTxId) {
	harness.wait_for(id, DurableTxStatus::Pending);
	wait_until(|| harness.broadcast() == first_builds(1), "the first attempt is sent");
	harness.engine().ownership.release(id);
	let expired = VerdictStatus::Failure(VerdictFailureKind::Expired).into();
	block_on(write_verdict(harness.engine(), &harness.entry(id), expired)).unwrap();
}

fn fee_estimate_unavailable() -> PrepareAnswer {
	Err(PolicyError { reason: "fee estimate unavailable".into() })
}

/// A fee estimate cannot be read while the node is unreachable. That is no
/// verdict: the transaction is asked about again a while later, and built
/// once the policy can answer.
#[test]
fn a_policy_that_cannot_answer_is_asked_again_later() {
	let asked = AtomicU8::new(0);
	let unavailable_twice =
		ScriptedPolicy::answering_with(move |ids| match asked.fetch_add(1, Ordering::SeqCst) {
			0 | 1 => fee_estimate_unavailable(),
			_ => answer_all_with(
				ids,
				Preparation::Ready { extrinsic: extrinsic_for_index(0), params: None },
			),
		});
	let harness = DeferredTxHarness::with_policy(unavailable_twice);
	let id = harness.defer_one();
	wait_until(|| harness.policy().batches().len() == 1, "the policy is asked");

	harness.timer().advance(ASK_AGAIN);
	wait_until(|| harness.policy().batches().len() == 2, "the policy is asked again");
	harness.timer().advance(ASK_AGAIN - Duration::from_millis(1));
	harness.settle();
	assert_eq!(harness.policy().batches().len(), 2);
	harness.timer().advance(Duration::from_millis(1));

	harness.wait_for(id, DurableTxStatus::Pending);
}

/// The policy breaks its contract and leaves a transaction out of its
/// answer. The engine cannot tell why, so the transaction waits as if the
/// policy had said so, rather than failing.
#[test]
fn a_transaction_its_policy_leaves_out_keeps_waiting() {
	let answering_nothing = ScriptedPolicy::answering_with(|_| Ok(HashMap::new()));
	let harness = DeferredTxHarness::with_policy(answering_nothing);
	let id = harness.defer_one();

	for round in 1..=3 {
		wait_until(|| harness.policy().batches().len() == round, "the policy is asked");
		harness.timer().advance(ASK_AGAIN);
	}

	wait_until(|| harness.policy().batches().len() == 4, "the batch is asked again");
	assert_eq!(harness.status(id), DurableTxStatus::PendingSubmission);
}

/// A transaction handed back to its policy is built again, but only after a
/// cooldown, so a policy whose builds keep failing cannot spin.
#[test]
fn a_transaction_handed_back_is_built_again_after_a_cooldown() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::building_everything());
	let id = harness.defer_one();
	hand_back_first_attempt(&harness, id);
	wait_until(
		|| harness.timer().remaining().contains(&REBUILD_COOLDOWN),
		"the rebuild cools down",
	);

	harness.timer().advance(REBUILD_COOLDOWN - Duration::from_millis(1));
	harness.settle();
	assert_eq!(harness.policy().batches().len(), 1);
	harness.timer().advance(Duration::from_millis(1));

	wait_until(|| harness.broadcast() == first_builds(2), "the rebuilt bytes are broadcast");
	assert_eq!(harness.policy().batches(), vec![vec![id], vec![id]]);
}

/// One transaction's builds keep failing, so it cools down before each
/// rebuild. A transaction deferred meanwhile in the same domain is built at
/// once: a cooldown belongs to its own transaction.
#[test]
fn a_cooling_transaction_does_not_delay_a_new_one() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::building_everything());
	let cooling = harness.defer_one();
	hand_back_first_attempt(&harness, cooling);
	wait_until(
		|| harness.timer().remaining().contains(&REBUILD_COOLDOWN),
		"the rebuild cools down",
	);

	let new = harness.defer_one();

	harness.wait_for(new, DurableTxStatus::Pending);
	assert_eq!(harness.status(cooling), DurableTxStatus::PendingSubmission);
	assert_eq!(harness.policy().batches(), vec![vec![cooling], vec![new]]);
}

/// The policy had nothing to say about a transaction, perhaps because it
/// waits for another transaction of its domain. Any change in the domain may
/// be what it waits for, so it is asked about again at once, here together
/// with a transaction registered meanwhile.
#[test]
fn a_change_in_the_domain_asks_again_at_once() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::always_waiting());
	let first = harness.defer_one();
	wait_until(|| harness.policy().batches().len() == 1, "the policy is asked");

	let second = harness.defer_one();

	let asked_together = || harness.policy().batches().contains(&vec![first, second]);
	wait_until(asked_together, "both are asked about without waiting");
}

/// The policy builds the first row of a batch and waits on the second.
/// Building the first is a change in the domain, so the second is asked
/// about again at once.
#[test]
fn a_waiting_row_is_asked_again_when_another_is_built() {
	let builds_first_row_only = ScriptedPolicy::answering_with(|ids| {
		let answer = |id: &DurableTxId| match id.0 {
			1 => Preparation::Ready { extrinsic: extrinsic_for_index(0), params: None },
			_ => Preparation::Wait(WaitCondition::AskAgain),
		};
		Ok(ids.iter().map(|id| (*id, answer(id))).collect())
	});
	let harness = DeferredTxHarness::with_policy(builds_first_row_only);

	let ids = harness.defer_repeated(2);

	assert_eq!(ids, vec![DurableTxId(1), DurableTxId(2)]);
	let asked_again = || harness.policy().batches().contains(&vec![ids[1]]);
	wait_until(asked_again, "the waiting row is asked again at once");
}

/// A watch still owned a waiting transaction when its round came, so the
/// worker held it back. A later round woken by another transaction's due
/// time, not by a change in the domain, must keep holding it: the release
/// changes nothing in the ledger, and is the only thing that tells the
/// worker to build it before it asks again, much later.
#[test]
fn a_held_transaction_is_built_once_released_after_a_round_it_was_not_due_in() {
	let cooling_asked = AtomicBool::new(false);
	let policy = ScriptedPolicy::answering_with(move |ids| {
		let answers = ids.iter().map(|id| match id.0 {
			1 if cooling_asked.swap(true, Ordering::SeqCst) => {
				(*id, Preparation::Wait(WaitCondition::AskAgain))
			},
			1 => (*id, Preparation::Ready { extrinsic: extrinsic_for_index(0), params: None }),
			_ => (*id, Preparation::Ready { extrinsic: extrinsic_for_index(1), params: None }),
		});
		Ok(answers.collect())
	});
	let harness = DeferredTxHarness::with_policy(policy);
	let cooling = harness.defer_one();
	assert_eq!(cooling, DurableTxId(1));
	hand_back_first_attempt(&harness, cooling);
	wait_until(
		|| harness.timer().remaining().contains(&REBUILD_COOLDOWN),
		"the rebuild cools down",
	);
	// Owned before it is written, so no worker ever sees it unowned.
	harness.engine().ownership.acquire(DurableTxId(2));
	let held = harness.leave_waiting_from_previous_process();
	assert_eq!(held, DurableTxId(2));
	harness.settle();

	harness.timer().advance(REBUILD_COOLDOWN);
	wait_until(|| harness.policy().batches().len() == 2, "the cooled-down rebuild is asked");
	harness.settle();
	harness.engine().ownership.release(held);

	harness.wait_for(held, DurableTxStatus::Pending);
	let batches = harness.policy().batches();
	assert_eq!(batches[..3], [vec![cooling], vec![cooling], vec![held]]);
}
