//! Rows that change under a build, and failures that send a row back to be
//! built.

use futures::channel::mpsc;
use parking_lot::Mutex;

use super::*;
use crate::{
	chain::{DispatchOutcome, MortalExtrinsic, WatchEvent},
	durable::{
		GiveUpReason,
		engine::{DurableRequest, DurableSubmission},
		testing::{PrepareScript, block_hash},
	},
	store::DbError,
};

/// What a racing write does to a row while its policy builds it.
type RaceWrite = fn(&rusqlite::Transaction<'_>, DurableTxId) -> Result<bool, DbError>;

/// A harness whose policy, asked about a row, first changes it with `race`
/// and then answers `preparation` for it.
fn racing_harness(preparation: Preparation, race: RaceWrite) -> DeferredTxHarness {
	let db_slot: Arc<Mutex<Option<Db>>> = Arc::default();
	let racing_db = db_slot.clone();
	let script: PrepareScript = Box::new(move |ids| {
		let db = racing_db.lock().clone().unwrap();
		let id = ids[0];
		let answer = answer_all_with(ids, preparation.clone());
		Box::pin(async move {
			db.write(move |tx| race(tx, id)).await.unwrap();
			answer
		})
	});
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::from_script(script));
	*db_slot.lock() = Some(harness.db().clone());
	harness
}

/// Registers `extrinsic`, rebuilt through `plan`, and returns its id and
/// the sender of its watch's events.
fn register_watched(
	harness: &DeferredTxHarness,
	extrinsic: MortalExtrinsic,
	plan: Option<SubmissionPlan>,
) -> (DurableTxId, mpsc::UnboundedSender<WatchEvent>) {
	let events = harness.chain().script_watch();
	let submission = DurableSubmission { extrinsic, plan };
	let request = DurableRequest::presigned(test_domain(), None, vec![submission]).unwrap();
	(harness.defer(request)[0], events)
}

/// Finalizes `extrinsic` in block 125 with a failed dispatch.
fn fail_on_chain(
	harness: &DeferredTxHarness,
	events: &mpsc::UnboundedSender<WatchEvent>,
	extrinsic: &MortalExtrinsic,
) {
	harness.chain().include(
		125,
		extrinsic.extrinsic.hash(),
		DispatchOutcome::Failed(String::new()),
	);
	let finalized = WatchEvent::InFinalizedBlock(block_hash(125));
	events.unbounded_send(finalized).unwrap();
}

/// The row changed while its policy was building it, for example because a
/// second engine on the same database gave up on it first. The build is not
/// an attempt, and the round made no progress.
#[test]
fn a_build_for_a_row_that_changed_meanwhile_starts_no_attempt() {
	let ready_now = Preparation::Ready { extrinsic: extrinsic_for_index(0), params: None };
	let given_up_elsewhere: RaceWrite =
		|tx, id| dao::abandon_submission(tx, id, &GiveUpReason::default());
	let harness = racing_harness(ready_now, given_up_elsewhere);

	let id = harness.defer_one();

	wait_until(|| harness.timer().sleeps() == 1, "the worker backs off");
	assert_eq!(harness.status(id), DurableTxStatus::Failure(DurableTxFailureKind::Abandoned));
	assert_eq!(harness.broadcast(), vec![]);
	assert!(!harness.engine().ownership.is_owned(id));
}

/// The policy gives up on a row that has already moved on, so the abandon
/// writes nothing and the round made no progress.
#[test]
fn giving_up_on_a_row_that_changed_meanwhile_fails_nothing() {
	let started_elsewhere: RaceWrite =
		|tx, id| dao::start_attempt(tx, id, &extrinsic(100, 100, 64), None);
	let harness = racing_harness(Preparation::GiveUp(GiveUpReason::default()), started_elsewhere);

	let id = harness.defer_one();

	wait_until(|| harness.timer().sleeps() == 1, "the worker backs off");
	assert_eq!(harness.status(id), DurableTxStatus::Pending);
}

/// The node includes the extrinsic but its dispatch fails, say on a fee the
/// policy can raise. The watch's verdict sends it back to the policy, which
/// builds and broadcasts new bytes instead of failing the transaction.
#[test]
fn a_failure_the_watch_proves_goes_back_to_the_policy_and_is_rebuilt() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::building_everything());
	let presigned = extrinsic(1, 100, 64);
	let (id, events) = register_watched(&harness, presigned.clone(), Some(test_plan(vec![])));

	fail_on_chain(&harness, &events, &presigned);

	let both = vec![presigned.extrinsic, extrinsic_for_index(0).extrinsic];
	wait_until(|| harness.broadcast() == both, "the rebuilt bytes are broadcast");
	assert_eq!(harness.policy().batches(), vec![vec![id]]);
	assert_eq!(harness.status(id), DurableTxStatus::Pending);
}

#[test]
fn a_watched_failure_without_a_policy_is_never_rebuilt() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::building_everything());
	let presigned = extrinsic(1, 100, 64);
	let (id, events) = register_watched(&harness, presigned.clone(), None);

	fail_on_chain(&harness, &events, &presigned);

	harness.wait_for(id, DurableTxStatus::Failure(DurableTxFailureKind::DispatchFailed));
	harness.settle();
	assert_eq!(harness.policy().batches(), Vec::<Vec<DurableTxId>>::new());
	assert_eq!(harness.broadcast(), vec![presigned.extrinsic]);
}

/// A policy may rebuild a transaction into the bytes of the attempt that
/// just failed, for example when nothing it signs over has changed. That is
/// a new attempt like any other: it is broadcast and watched, so its own
/// verdict reaches the policy, rather than being refused forever.
#[test]
fn a_rebuild_into_the_failed_attempts_bytes_is_broadcast_again() {
	let presigned = extrinsic(1, 100, 64);
	let same_bytes = Preparation::Ready { extrinsic: presigned.clone(), params: None };
	let rebuilding_the_same =
		ScriptedPolicy::answering_with(move |ids| answer_all_with(ids, same_bytes.clone()));
	let harness = DeferredTxHarness::with_policy(rebuilding_the_same);
	let (id, events) = register_watched(&harness, presigned.clone(), Some(test_plan(vec![])));

	fail_on_chain(&harness, &events, &presigned);

	let twice = vec![presigned.extrinsic.clone(), presigned.extrinsic];
	wait_until(|| harness.broadcast() == twice, "the rebuilt bytes are broadcast");
	assert_eq!(harness.status(id), DurableTxStatus::Pending);
	assert!(harness.engine().ownership.is_owned(id));
}

/// A watch writes the failure that sends its transaction back to the policy
/// before it lets the transaction go. A build in that gap would start a
/// second watch beside the first, so the row waits until the release. The
/// release changes nothing in the ledger, so without hearing it the worker
/// would build the row only after it asks again, much later.
#[test]
fn a_waiting_row_still_owned_by_a_watch_is_built_once_released() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::building_everything());
	// Owned before it is written, so no worker ever sees it unowned. A fresh
	// ledger gives its first row id 1.
	harness.engine().ownership.acquire(DurableTxId(1));
	let id = harness.leave_waiting_from_previous_process();
	assert_eq!(id, DurableTxId(1));

	wait_until(|| harness.timer().sleeps() == 1, "the worker backs off");
	assert_eq!(harness.policy().batches(), Vec::<Vec<DurableTxId>>::new());

	harness.engine().ownership.release(id);

	harness.wait_for(id, DurableTxStatus::Pending);
	assert_eq!(harness.policy().batches(), vec![vec![id]]);
}

/// A worker returns once a round finds its domain has no waiting row. A transaction
/// deferred just then must still get a worker, from the builder, rather
/// than wait with nobody to build it.
#[test]
fn a_transaction_deferred_as_its_worker_returns_is_still_built() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::building_everything());

	for _ in 0..30 {
		let id = harness.defer_one();
		harness.wait_for(id, DurableTxStatus::Pending);
	}

	assert_eq!(harness.policy().batches().len(), 30);
}

/// Two workers for one domain would build its rows twice, broadcasting two
/// attempts of one transaction. Rows deferred while workers drain and the
/// builder restarts them must still meet one worker at a time.
#[test]
fn a_domain_never_has_two_workers_building_at_once() {
	let in_flight = Arc::new(AtomicUsize::new(0));
	let most_in_flight = Arc::new(AtomicUsize::new(0));
	let builds = Arc::new(AtomicU8::new(0));
	let (counting, most) = (in_flight.clone(), most_in_flight.clone());
	let script: PrepareScript = Box::new(move |ids| {
		let now = counting.fetch_add(1, Ordering::SeqCst) + 1;
		most.fetch_max(now, Ordering::SeqCst);
		let answers = ids.iter().map(|id| {
			let index = builds.fetch_add(1, Ordering::SeqCst);
			(*id, Preparation::Ready { extrinsic: extrinsic_for_index(index), params: None })
		});
		let answer = Ok(answers.collect());
		let counting = counting.clone();
		Box::pin(async move {
			std::thread::sleep(core::time::Duration::from_millis(2));
			counting.fetch_sub(1, Ordering::SeqCst);
			answer
		})
	});
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::from_script(script));

	let ids: Vec<DurableTxId> = (0..30).map(|_| harness.defer_one()).collect();

	for id in ids {
		harness.wait_for(id, DurableTxStatus::Pending);
	}
	assert_eq!(most_in_flight.load(Ordering::SeqCst), 1);
}
