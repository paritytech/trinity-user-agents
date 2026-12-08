//! The engine over a chain that lets go of every finalized block it is not
//! asked to hold: what a build and a search need must be held in time.

use core::time::Duration;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use futures::{
	channel::oneshot,
	executor::block_on,
	future::{AbortHandle, Abortable},
};
use parking_lot::Mutex;
use tempfile::TempDir;

use super::*;
use crate::{
	chain::{
		ChainHeads, DispatchOutcome, EncodedExtrinsic, HashAndNumber, HeadEvent, Mortality, Node,
		WatchEvent, announce, finalized_event, method_count, serve_timed,
	},
	chain_runtime::{ChainRuntime, Hold},
	durable::{
		dao,
		model::{DurableTxEntry, DurableTxFailureKind},
		oracle::{DurableRegistry, Unobservable},
		policy::Preparation,
		testing::{
			GENESIS, PrepareScript, ScriptedPolicy, ServesTestDomains, answer_all_with, block,
			block_hash, engine_with, insert, open_db, test_submission,
		},
	},
	host_internal::extrinsic::tests::system_events,
	test_support::{ANSWER_WAIT, ScriptedProvider, finish, notification_sender, wait_until},
	time::ManualTimer,
};

/// How long the eras of the fixture's builds last.
const PERIOD: u64 = 8;

/// How long a watch that hears nothing keeps its transaction.
const SILENCE: Duration = Duration::from_secs(30);

/// The extrinsic build `index` of a fixture signs when the chain's finalized
/// block is `birth`.
fn built(index: u8, birth: u64) -> MortalExtrinsic {
	extrinsic(index, birth, PERIOD)
}

/// An engine building the test domain's rows over a chain finalized at block
/// 100 that serves a finalized block only while it is held. Each build is
/// born at the block finalized when its policy is asked, as a build that
/// reads its birth from the chain is.
struct Held {
	_dir: TempDir,
	chain: Arc<FakeChain>,
	engine: Arc<DurableTxEngine>,
	timer: Arc<ManualTimer>,
	policy: Arc<ScriptedPolicy>,
}

/// What a fixture's policy does once it has picked a birth block.
enum Build {
	/// Answers for the first `builds` batches, and has nothing to say about a
	/// later one. The chain finalizes `takes` blocks while each build runs.
	Answer { builds: usize, takes: u64 },
	/// Answers once the sender fires.
	WaitFor(oneshot::Receiver<()>),
}

fn held(build: Build) -> Held {
	let chain = FakeChain::new(100, 100);
	chain.state().serves_only_held = true;
	let policy = Arc::new(ScriptedPolicy::from_script(script(&chain, build)).declining_retries());
	let registry = DurableRegistry::new().with_domain(
		domain(),
		GENESIS,
		Arc::new(Unobservable),
		policy.clone(),
	);
	let (dir, engine, timer) = engine_with(&chain, registry);
	Held { _dir: dir, chain, engine, timer, policy }
}

fn script(chain: &Arc<FakeChain>, build: Build) -> PrepareScript {
	let chain = chain.clone();
	let (index, batches) = (AtomicU8::new(0), AtomicUsize::new(0));
	let (builds, takes, gate) = match build {
		Build::Answer { builds, takes } => (builds, takes, None),
		Build::WaitFor(gate) => (usize::MAX, 0, Some(gate)),
	};
	let gate = Mutex::new(gate);
	Box::new(move |ids| {
		let birth = chain.state().finalized;
		chain.finalize_to(birth + takes);
		let answer = if batches.fetch_add(1, Ordering::SeqCst) < builds {
			let extrinsic = built(index.fetch_add(1, Ordering::SeqCst), birth);
			answer_all_with(ids, Preparation::Ready { extrinsic, params: None })
		} else {
			Ok(Default::default())
		};
		let gate = gate.lock().take();
		Box::pin(async move {
			if let Some(gate) = gate {
				let _ = gate.await;
			}
			answer
		})
	})
}

impl Held {
	/// Defers one transaction of the test domain.
	fn defer(&self) -> DurableTxId {
		let request =
			DurableRequest::deferred(domain(), None, vec![test_submission(vec![])]).unwrap();
		block_on(self.engine.execute(request)).unwrap()[0]
	}

	fn status(&self, id: DurableTxId) -> DurableTxStatus {
		block_on(self.engine.status(id)).unwrap().unwrap()
	}

	fn wait_for(&self, id: DurableTxId, status: DurableTxStatus) {
		wait_until(|| self.status(id) == status, "the transaction reaches its status");
	}

	fn entry(&self, id: DurableTxId) -> DurableTxEntry {
		block_on(self.engine.db.read(move |conn| dao::entry(conn, id)))
			.unwrap()
			.unwrap()
	}

	fn holds(&self) -> Vec<Hold> {
		self.chain.holds().live()
	}

	fn wait_for_holds(&self, holds: &[Hold]) {
		wait_until(|| self.holds() == holds, "the engine gives the chain its holds");
	}

	/// Defers one transaction and waits until its build, born at block 100,
	/// is submitted and its watch, which the node never answers, has given
	/// it up to recovery.
	fn built_and_left_by_a_silent_watch(&self) -> DurableTxId {
		let id = self.defer();
		self.wait_for(id, DurableTxStatus::Pending);
		// The watch starts its wait at a moment the test cannot see, so time
		// passes until that wait is over.
		let given_up = || {
			self.timer.advance(SILENCE);
			!self.engine.ownership.is_owned(id)
		};
		wait_until(given_up, "the silent watch gives the row up");
		id
	}

	/// One recovery pass with the chain finalized at `number`, and the row's
	/// search cursor after it.
	fn pass_at(&self, id: DurableTxId, number: u64) -> Option<u64> {
		self.chain.finalize_to(number);
		block_on(self.engine.run_pass());
		block_on(self.engine.db.read(move |conn| dao::entry(conn, id)))
			.unwrap()
			.and_then(|entry| entry.scanned_to)
	}
}

/// A hold over the blocks `from..=until`.
fn closed(from: u64, until: u64) -> Hold {
	Hold { from: Some(from), until: Some(until), opened_at: None }
}

/// A build takes its guard before its policy reads the chain, so the birth
/// block it picks is held, and the hold closes over the window of what it
/// committed.
#[test]
fn a_build_holds_its_chain_from_before_the_policy_picks_a_birth_block() {
	let (release, gate) = oneshot::channel();
	let fixture = held(Build::WaitFor(gate));

	let id = fixture.defer();
	wait_until(|| fixture.policy.batches().len() == 1, "the policy is asked");
	let building = fixture.holds();
	fixture.chain.finalize_to(103);
	release.send(()).unwrap();

	fixture.wait_for(id, DurableTxStatus::Pending);
	fixture.wait_for_holds(&[closed(100, 108)]);
	assert_eq!(building, vec![Hold { from: None, until: None, opened_at: Some(100) }]);
	assert_eq!(fixture.entry(id).window.birth, 100);
	let holds = fixture.chain.holds();
	assert!((100..=103).all(|number| holds.keeps(number)));
	assert_eq!(holds.registered, 1);
}

/// One row settles while a sibling still waits for its policy to build it.
/// A row with no attempt has no window, so nothing is held for it.
#[test]
fn the_hold_is_dropped_once_no_row_awaits_a_verdict_though_one_waits_to_be_built() {
	let fixture = held(Build::Answer { builds: 1, takes: 0 });
	let events = fixture.chain.script_watch();
	let settling = fixture.defer();
	fixture.wait_for(settling, DurableTxStatus::Pending);
	fixture.wait_for_holds(&[closed(100, 108)]);
	let waiting = fixture.defer();
	let asked_about = |id| fixture.policy.batches().iter().any(|batch| batch.contains(&id));
	wait_until(|| asked_about(waiting), "the policy is asked about the sibling");

	fixture
		.chain
		.include(101, built(0, 100).extrinsic.hash(), DispatchOutcome::Succeeded);
	fixture.chain.finalize_to(101);
	events.unbounded_send(WatchEvent::InFinalizedBlock(block_hash(101))).unwrap();

	fixture.wait_for(settling, DurableTxStatus::FinalizedSuccess { at: Some(block(101)) });
	fixture.wait_for_holds(&[]);
	assert_eq!(fixture.status(waiting), DurableTxStatus::PendingSubmission);
}

/// The host stops recovery as soon as the last verdict is in. The hold does
/// not wait for a pass that will never run.
#[test]
fn cancelling_recovery_after_the_last_verdict_still_drops_the_hold() {
	let fixture = held(Build::Answer { builds: 0, takes: 0 });
	let heads = fixture.chain.script_heads();
	let attempt = built(0, 100);
	let id = insert(&fixture.engine.db, &domain(), attempt.clone());
	fixture.wait_for_holds(&[closed(100, 108)]);
	let (recovery, registration) = AbortHandle::new_pair();
	let engine = fixture.engine.clone();
	std::thread::spawn(move || {
		let _ = block_on(Abortable::new(engine.run_until_settled(), registration));
	});

	fixture.chain.include(101, attempt.extrinsic.hash(), DispatchOutcome::Succeeded);
	fixture.chain.finalize_to(101);
	heads.unbounded_send(Ok(HeadEvent::Finalized(block(101)))).unwrap();
	fixture.wait_for(id, DurableTxStatus::FinalizedSuccess { at: Some(block(101)) });
	recovery.abort();

	fixture.wait_for_holds(&[]);
}

/// A transaction is built over two blocks and submitted, and the node never
/// reports on it. Its watch gives up after its silence timeout, so the first
/// pass runs when the node has long let go of the birth block. Every pass
/// still reads on from where the last one stopped, and the transaction
/// expires one block past its death.
#[test]
fn a_transaction_its_watch_lost_is_searched_from_its_birth_and_expires_after_its_death() {
	let fixture = held(Build::Answer { builds: 1, takes: 2 });
	let id = fixture.built_and_left_by_a_silent_watch();
	let window = fixture.entry(id).window;
	assert_eq!((window.birth, window.death()), (100, 108));

	let cursors = [106, 107, 108].map(|finalized| fixture.pass_at(id, finalized));
	let still_pending = fixture.status(id);
	fixture.pass_at(id, 109);

	assert_eq!(cursors, [Some(106), Some(107), Some(108)]);
	assert_eq!(still_pending, DurableTxStatus::Pending);
	assert_eq!(fixture.status(id), DurableTxStatus::Failure(DurableTxFailureKind::Expired));
	fixture.wait_for_holds(&[]);
}

/// The transaction is finalized after its watch gave it up, and the pass
/// that looks for it runs after the node has let go of that block.
fn settles_from_a_block_finalized_after_its_watch_ended(
	outcome: DispatchOutcome,
	settled: DurableTxStatus,
) {
	let fixture = held(Build::Answer { builds: 1, takes: 2 });
	let id = fixture.built_and_left_by_a_silent_watch();

	fixture.chain.include(104, built(0, 100).extrinsic.hash(), outcome);
	fixture.pass_at(id, 107);

	assert_eq!(fixture.status(id), settled);
	fixture.wait_for_holds(&[]);
}

#[test]
fn a_transaction_finalized_after_its_watch_ended_is_found_with_its_success() {
	settles_from_a_block_finalized_after_its_watch_ended(
		DispatchOutcome::Succeeded,
		DurableTxStatus::FinalizedSuccess { at: Some(block(104)) },
	);
}

#[test]
fn a_transaction_finalized_after_its_watch_ended_is_found_with_its_failed_dispatch() {
	settles_from_a_block_finalized_after_its_watch_ended(
		DispatchOutcome::Failed("scripted".to_string()),
		DurableTxStatus::Failure(DurableTxFailureKind::DispatchFailed),
	);
}

/// An engine over a scripted node's follow hub, with one row left by a
/// previous process: born at block 4 and included in block 5, which is
/// finalized while the hub has no follow.
struct OverTheHub {
	_dir: TempDir,
	node: Arc<std::sync::Mutex<Node>>,
	provider: Arc<ScriptedProvider>,
	chain: ChainRuntime,
	engine: Arc<DurableTxEngine>,
	id: DurableTxId,
}

/// The extrinsic of [`OverTheHub`]'s row.
fn left_pending() -> EncodedExtrinsic {
	EncodedExtrinsic::new(vec![0x10, 7, 7, 7, 7])
}

fn over_the_hub() -> OverTheHub {
	let mut node = Node::new(3, 8);
	let birth = node.block(4);
	node.fill_block(
		5,
		vec![left_pending().bytes().to_vec()],
		system_events(&[(0, "ExtrinsicSuccess")]),
	);
	let (node, provider, chain, timer) = serve_timed(node);
	let (dir, db) = open_db();
	let attempt =
		MortalExtrinsic { extrinsic: left_pending(), mortality: Mortality::new(birth, 4).unwrap() };
	let id = insert(&db, &domain(), attempt);
	let chain_access = Arc::new(chain.clone());
	let engine = DurableTxEngine::new(DurableDeps {
		db,
		registry: DurableRegistry::new().serving(domain(), Arc::new(Unobservable)),
		heads: chain_access.clone(),
		blocks: chain_access.clone(),
		validator: chain_access.clone(),
		submitter: chain_access,
		timer: timer.clone(),
		spawner: crate::Spawner::for_test(),
	});
	let fixture = OverTheHub { _dir: dir, node, provider, chain, engine, id };
	finish(ANSWER_WAIT, fixture.chain.heads(GENESIS)).unwrap();

	announce(&fixture.node, &fixture.provider, finalized_event(&fixture.node, 4));
	fixture.wait_for_scan(4);
	let stop = fixture.node.lock().unwrap().stop_follows_and_finalize(6);
	for frame in stop {
		notification_sender(&fixture.provider).unbounded_send(frame).unwrap();
	}
	let reopen_pause = Duration::from_secs(1);
	wait_until(|| timer.remaining().contains(&reopen_pause), "the hub pauses before it reopens");
	timer.advance(reopen_pause);
	fixture.wait_for_scan(6);
	fixture
}

impl OverTheHub {
	fn block(&self, number: u64) -> HashAndNumber {
		self.node.lock().unwrap().block(number)
	}

	/// Waits until the hub has scanned block `number` for the engine's hold.
	fn wait_for_scan(&self, number: u64) {
		let hub = self.chain.follow_hub(GENESIS).unwrap();
		let hash = self.block(number).hash;
		let scanned =
			|| finish(ANSWER_WAIT, hub.scanned(hash)).is_ok_and(|scanned| scanned.is_some());
		wait_until(scanned, "the hub scans the block the engine holds");
	}

	fn status(&self) -> DurableTxStatus {
		let id = self.id;
		block_on(self.engine.status(id)).unwrap().unwrap()
	}
}

/// The search reads the blocks the hub scanned from its record, and the one
/// block no follow reported on the legacy path, where it finds the
/// transaction and its outcome.
#[test]
fn a_block_no_follow_reported_is_searched_on_the_legacy_path() {
	let fixture = over_the_hub();

	finish(ANSWER_WAIT, fixture.engine.run_pass());

	let found = DurableTxStatus::FinalizedSuccess { at: Some(fixture.block(5)) };
	assert_eq!(fixture.status(), found);
	assert_eq!(method_count(&fixture.provider, "chain_getBlockHash"), 1);
}

/// A success recorded at a block no follow reported is checked against the
/// canonical hash the legacy path gives for its height.
#[test]
fn a_success_recorded_in_a_block_no_follow_reported_is_confirmed_on_the_legacy_path() {
	let fixture = over_the_hub();
	let recorded = DurableTxStatus::PendingSuccess { at: fixture.block(5) };
	let id = fixture.id;
	let write = fixture.engine.db.write(move |tx| {
		let observed = dao::entry(tx, id)?.expect("the row has an attempt");
		dao::compare_and_set(tx, &observed, recorded, None)
	});
	assert!(block_on(write).unwrap());

	finish(ANSWER_WAIT, fixture.engine.run_pass());

	let confirmed = DurableTxStatus::FinalizedSuccess { at: Some(fixture.block(5)) };
	assert_eq!(fixture.status(), confirmed);
	assert_eq!(method_count(&fixture.provider, "chain_getBlockHash"), 1);
	// No body is read: the record of the success is all that is checked.
	assert_eq!(method_count(&fixture.provider, "\"chain_getBlock\""), 0);
}
