//! Rows that wait for a tag their domain fires.

use futures::channel::oneshot;
use parking_lot::Mutex;

use super::{super::backoff::ASK_AGAIN, *};
use crate::durable::{policy::PendingSubmissionWaitTag, testing::PrepareScript};

fn tag(byte: u8) -> PendingSubmissionWaitTag {
	PendingSubmissionWaitTag(vec![byte])
}

/// The answer of the `round`th time the policy is asked, counting from 0:
/// a wait for `tag` first, then a build.
fn wait_once_for(tag: &PendingSubmissionWaitTag, round: u8, ids: &[DurableTxId]) -> PrepareAnswer {
	match round {
		0 => answer_all_with(ids, Preparation::Wait(WaitCondition::Tag(tag.clone()))),
		_ => answer_all_with(ids, Preparation::Ready { extrinsic: extrinsic_for_index(0), params: None }),
	}
}

/// A policy that first waits for `tag` on every row, then builds every row.
fn waiting_once_for(tag: PendingSubmissionWaitTag) -> ScriptedPolicy {
	let asked = AtomicU8::new(0);
	ScriptedPolicy::answering_with(move |ids| {
		wait_once_for(&tag, asked.fetch_add(1, Ordering::SeqCst), ids)
	})
}

/// [`waiting_once_for`], whose first answer comes only once the returned
/// sender fires.
fn gated_waiting_once_for(tag: PendingSubmissionWaitTag) -> (oneshot::Sender<()>, ScriptedPolicy) {
	let (release, released) = oneshot::channel::<()>();
	let gate = Mutex::new(Some(released));
	let asked = AtomicU8::new(0);
	let script: PrepareScript = Box::new(move |ids| {
		let answer = wait_once_for(&tag, asked.fetch_add(1, Ordering::SeqCst), ids);
		let first_gate = gate.lock().take();
		Box::pin(async move {
			if let Some(released) = first_gate {
				let _ = released.await;
			}
			answer
		})
	});
	(release, ScriptedPolicy::from_script(script))
}

/// The tag stands for what the policy waits for, such as what a key holds.
/// It fires when that changes, so the row is asked about again without
/// waiting for the interval.
#[test]
fn a_row_waiting_for_a_tag_is_asked_again_when_it_fires() {
	let harness = DeferredTxHarness::with_policy(waiting_once_for(tag(1)));
	let id = harness.defer_one();
	wait_until(|| harness.policy().batches().len() == 1, "the policy is asked");

	harness.engine().on_wait_tag(&test_domain(), &tag(1));

	harness.wait_for(id, DurableTxStatus::Pending);
}

/// Another tag says nothing about what this row waits for.
#[test]
fn a_row_is_not_asked_again_for_another_tag() {
	let harness = DeferredTxHarness::with_policy(waiting_once_for(tag(1)));
	harness.defer_one();
	wait_until(|| harness.policy().batches().len() == 1, "the policy is asked");

	harness.engine().on_wait_tag(&test_domain(), &tag(2));

	harness.settle();
	assert_eq!(harness.policy().batches().len(), 1);
}

/// A policy can decide on its own clock, as a wait limit does, so a tag
/// that never fires must not keep the row from being asked again.
#[test]
fn a_row_waiting_for_a_tag_is_still_asked_again_after_the_interval() {
	let harness = DeferredTxHarness::with_policy(waiting_once_for(tag(1)));
	harness.defer_one();
	wait_until(|| harness.policy().batches().len() == 1, "the policy is asked");

	harness.timer().advance(ASK_AGAIN);

	wait_until(|| harness.policy().batches().len() == 2, "the policy is asked again");
}

/// The tag fires while the policy still reads the chain, before its answer
/// says the row waits for it. The row must still wake, or it would wait the
/// whole interval for a change that already happened.
#[test]
fn a_tag_fired_while_the_policy_decides_still_wakes_the_row() {
	let (release, policy) = gated_waiting_once_for(tag(1));
	let harness = DeferredTxHarness::with_policy(policy);
	let id = harness.defer_one();
	wait_until(|| harness.policy().batches().len() == 1, "the policy is asked");

	harness.engine().on_wait_tag(&test_domain(), &tag(1));
	release.send(()).unwrap();

	harness.wait_for(id, DurableTxStatus::Pending);
}
