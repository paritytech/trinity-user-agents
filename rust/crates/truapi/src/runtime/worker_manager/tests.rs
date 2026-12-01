use std::sync::Weak;

use super::*;

/// Observer recording every transition in delivery order.
#[derive(Default)]
struct Recorder {
	seen: Mutex<Vec<(String, WorkerTransition)>>,
	latest: Mutex<Option<Arc<WorkerAttempt>>>,
}

impl Recorder {
	fn latest(&self) -> Arc<WorkerAttempt> {
		self.latest.lock().unwrap().clone().expect("engine received a start")
	}

	fn record(&self, product_id: &ProductId, transition: WorkerTransition) {
		self.seen
			.lock()
			.expect("recorder mutex poisoned")
			.push((product_id.to_string(), transition));
	}

	fn seen(&self) -> Vec<(String, WorkerTransition)> {
		self.seen.lock().expect("recorder mutex poisoned").clone()
	}
}

impl WorkerEngine for Recorder {
	fn start(&self, product_id: &ProductId, attempt: Arc<WorkerAttempt>) {
		*self.latest.lock().unwrap() = Some(attempt);
		self.record(product_id, WorkerTransition::Start);
	}

	fn stop(&self, product_id: &ProductId, _attempt_id: u64) {
		self.record(product_id, WorkerTransition::Stop);
	}
}

/// The attempt serving `product`, or one the manager never issued when nothing holds it.
fn current(manager: &WorkerManager, product: &ProductId) -> u64 {
	manager.ledger().references.get(product).map_or(0, |demand| demand.attempt_id)
}

fn manager() -> Arc<WorkerManager> {
	super::new(Spawner::with_test_scheduler(|_| {}))
}

fn exited(manager: &WorkerManager, product: &ProductId, attempt: u64, now: u64) -> Option<u64> {
	match manager.fail(product, attempt, "test crash", None, now) {
		Some(Retry::After(wait)) => Some(wait.as_millis() as u64),
		Some(Retry::Now) | None => None,
	}
}

fn observed() -> (Arc<WorkerManager>, Arc<Recorder>) {
	let manager = manager();
	let recorder = Arc::new(Recorder::default());
	assert!(manager.install_engine(recorder.clone()));
	(manager, recorder)
}

#[test]
fn first_reference_starts_and_last_release_stops() {
	let (manager, recorder) = observed();
	manager.acquire(&ProductId::for_test("a.dot"));
	manager.acquire(&ProductId::for_test("a.dot"));
	manager.release(&ProductId::for_test("a.dot"));
	manager.release(&ProductId::for_test("a.dot"));
	manager.acquire(&ProductId::for_test("a.dot"));
	assert_eq!(
		recorder.seen(),
		vec![
			("a.dot".to_string(), WorkerTransition::Start),
			("a.dot".to_string(), WorkerTransition::Stop),
			("a.dot".to_string(), WorkerTransition::Start),
		]
	);
}

#[test]
fn releasing_without_a_reference_is_a_no_op() {
	let (manager, recorder) = observed();
	manager.release(&ProductId::for_test("a.dot"));
	assert!(recorder.seen().is_empty());
	manager.acquire(&ProductId::for_test("a.dot"));
	manager.release(&ProductId::for_test("a.dot"));
	manager.release(&ProductId::for_test("a.dot"));
	assert_eq!(
		recorder.seen(),
		vec![
			("a.dot".to_string(), WorkerTransition::Start),
			("a.dot".to_string(), WorkerTransition::Stop),
		]
	);
	assert_eq!(manager.count(&ProductId::for_test("a.dot")), 0);
}

#[test]
fn a_worker_that_exits_while_needed_is_started_again() {
	let (manager, recorder) = observed();
	let product = ProductId::for_test("a.dot");
	assert_eq!(exited(&manager, &product, current(&manager, &product), 0), None);
	assert!(recorder.seen().is_empty(), "a worker nothing needs stays stopped");
	manager.acquire(&product);
	manager.acquire(&product);
	assert_eq!(
		exited(&manager, &product, current(&manager, &product), 0),
		None,
		"restarted at once"
	);
	assert_eq!(manager.count(&product), 2, "the references stand");
	manager.release(&product);
	manager.release(&product);
	assert_eq!(
		recorder.seen(),
		vec![
			("a.dot".to_string(), WorkerTransition::Start),
			("a.dot".to_string(), WorkerTransition::Stop),
			("a.dot".to_string(), WorkerTransition::Start),
			("a.dot".to_string(), WorkerTransition::Stop),
		]
	);
}

// A worker that keeps crashing waits longer before each restart, and the
// host hears it is not working on the run's third crash; a quiet minute
// starts a new run, but only after a worker that ran.
#[test]
fn a_worker_that_keeps_crashing_backs_off_and_the_host_is_told() {
	struct Host {
		manager: Weak<WorkerManager>,
		notices: Mutex<Vec<(ProductId, u32)>>,
	}
	impl WorkerCrashObserver for Host {
		fn worker_crashing(&self, product: &ProductId, crashes: u32) {
			assert!(self.manager.upgrade().unwrap().is_unlocked());
			self.notices.lock().unwrap().push((product.clone(), crashes));
		}
	}

	let manager = manager();
	let product = ProductId::for_test("a.dot");
	manager.acquire(&product);
	let host = Arc::new(Host { manager: Arc::downgrade(&manager), notices: Mutex::default() });
	assert!(manager.set_crash_observer(host.clone()));
	let recorder = Arc::new(Recorder::default());
	assert!(manager.install_engine(recorder.clone()));
	let crash = |now_ms| {
		let attempt = recorder.latest();
		let execution = open(&manager, &attempt).expect("fresh attempt");
		attempt.module_started();
		execution.connected();
		exited(&manager, &product, attempt.id(), now_ms)
	};
	let waits: Vec<_> = (0..12)
		.map(|n| {
			let attempt = current(&manager, &product);
			manager.restart(&product, attempt);
			crash(n * 10)
		})
		.collect();
	let old = recorder.latest();
	let waiting = old.id();
	let starts = || {
		recorder
			.seen()
			.iter()
			.filter(|(_, event)| *event == WorkerTransition::Start)
			.count()
	};
	let restarts_before = starts();
	manager.restart(&product, waiting);
	manager.restart(&product, waiting);
	let quiet = CRASH_RUN_WINDOW_MS + 1;
	let after_quiet = crash(11 * 10 + quiet);
	assert!(!old.module_started());
	let never_ran = exited(&manager, &product, current(&manager, &product), 11 * 10 + 2 * quiet);

	assert_eq!(
		(
			waits,
			starts() - restarts_before,
			after_quiet,
			never_ran,
			host.notices.lock().unwrap().clone()
		),
		(
			vec![
				None,
				Some(1_000),
				Some(2_000),
				Some(4_000),
				Some(8_000),
				Some(16_000),
				Some(32_000),
				Some(64_000),
				Some(128_000),
				Some(256_000),
				Some(RESTART_BACKOFF_LONGEST.as_millis() as u64),
				Some(RESTART_BACKOFF_LONGEST.as_millis() as u64),
			],
			// The restart once, not twice, then the new run's at once.
			2,
			None,
			// A start that fails slowly is still the worker failing, whatever
			// an attempt it replaced reports.
			Some(1_000),
			vec![(product, CRASH_NOTICE_AFTER)]
		)
	);
}

// A reload starts the product afresh, so the crashes of the version it replaces
// do not count against the one that follows.
#[test]
fn a_reload_ends_the_run_of_crashes() {
	let (manager, _recorder) = observed();
	let product = ProductId::for_test("a.dot");
	manager.acquire(&product);
	let crash = |now_ms| exited(&manager, &product, current(&manager, &product), now_ms);
	assert_eq!((crash(0), crash(1)), (None, Some(1_000)), "the second crash of a run waits");
	manager.restart(&product, current(&manager, &product));
	assert_eq!(crash(2), Some(2_000), "retry also backs off when the host omits crash notices");
	manager.reload(&product);
	assert_eq!(crash(3), None, "the reloaded worker's first crash restarts at once");
}

#[test]
fn products_are_counted_separately() {
	let (manager, recorder) = observed();
	manager.acquire(&ProductId::for_test("a.dot"));
	manager.acquire(&ProductId::for_test("b.dot"));
	manager.release(&ProductId::for_test("a.dot"));
	manager.release(&ProductId::for_test("b.dot"));
	assert_eq!(
		recorder.seen(),
		vec![
			("a.dot".to_string(), WorkerTransition::Start),
			("b.dot".to_string(), WorkerTransition::Start),
			("a.dot".to_string(), WorkerTransition::Stop),
			("b.dot".to_string(), WorkerTransition::Stop),
		]
	);
}

/// Observer that takes and drops a reference of its own from inside the
/// callback, which is what a host does when a `Stop` makes it tear down a
/// holder that still held a reference.
struct Reentrant {
	manager: Weak<WorkerManager>,
	seen: Mutex<Vec<WorkerTransition>>,
	/// Cleared after the one re-entrant pair, so the pair it produces does
	/// not produce another.
	reenter_on_stop: Mutex<bool>,
}

impl WorkerEngine for Reentrant {
	fn start(&self, _product_id: &ProductId, _: Arc<WorkerAttempt>) {
		self.seen.lock().expect("recorder mutex poisoned").push(WorkerTransition::Start);
	}

	fn stop(&self, product_id: &ProductId, _attempt_id: u64) {
		self.seen.lock().expect("recorder mutex poisoned").push(WorkerTransition::Stop);
		if core::mem::take(&mut *self.reenter_on_stop.lock().expect("gate mutex poisoned")) {
			let manager = self.manager.upgrade().expect("manager outlives its engine");
			manager.acquire(product_id);
			manager.release(product_id);
		}
	}
}

#[test]
fn a_reentrant_call_from_the_engine_does_not_deadlock() {
	let manager = manager();
	let engine = Arc::new(Reentrant {
		manager: Arc::downgrade(&manager),
		seen: Mutex::new(Vec::new()),
		reenter_on_stop: Mutex::new(true),
	});
	assert!(manager.install_engine(engine.clone()));

	manager.acquire(&ProductId::for_test("a.dot"));
	manager.release(&ProductId::for_test("a.dot"));

	// The nested pair runs while the outer `Stop` is still on the stack, so
	// its own `Start`/`Stop` are delivered after it, by the outer drain.
	assert_eq!(
		*engine.seen.lock().expect("recorder mutex poisoned"),
		vec![
			WorkerTransition::Start,
			WorkerTransition::Stop,
			WorkerTransition::Start,
			WorkerTransition::Stop,
		]
	);
	assert_eq!(manager.count(&ProductId::for_test("a.dot")), 0);
}

/// Observer that reports what it was given and then blocks in its first
/// callback until released, so another thread can cross zero meanwhile.
struct Gated {
	manager: Weak<WorkerManager>,
	seen: Mutex<Vec<WorkerTransition>>,
	entered: std::sync::mpsc::SyncSender<()>,
	gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl WorkerEngine for Gated {
	fn start(&self, _product_id: &ProductId, attempt: Arc<WorkerAttempt>) {
		self.seen.lock().expect("recorder mutex poisoned").push(WorkerTransition::Start);
		let gate = self.gate.lock().expect("gate mutex poisoned").take();
		let Some(gate) = gate else {
			return;
		};
		let manager = self.manager.upgrade().unwrap();
		let (closed, received) = std::sync::mpsc::channel();
		let result = manager.open_execution::<(), WorkerOpenError>(&attempt, |execution| {
			let execution = execution.clone();
			self.entered.send(()).expect("test thread gone");
			gate.recv().expect("test thread gone");
			let transport =
				TestTransport(Box::new(move || closed.send(execution.is_current()).unwrap()));
			Ok(((), Arc::new(transport)))
		});
		assert_eq!(result, Err(WorkerOpenError::Closed));
		assert_eq!(received.try_recv(), Ok(false), "a late resource closes before start returns");
	}

	fn stop(&self, _product_id: &ProductId, _attempt_id: u64) {
		self.seen.lock().expect("recorder mutex poisoned").push(WorkerTransition::Stop);
	}
}

#[test]
fn a_transition_still_being_reported_holds_back_the_next_one() {
	let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
	let (gate_tx, gate_rx) = std::sync::mpsc::sync_channel(1);
	let manager = manager();
	let engine = Arc::new(Gated {
		manager: Arc::downgrade(&manager),
		seen: Mutex::new(Vec::new()),
		entered: entered_tx,
		gate: Mutex::new(Some(gate_rx)),
	});
	assert!(manager.install_engine(engine.clone()));
	let seen = || engine.seen.lock().expect("recorder mutex poisoned").clone();

	let starting = std::thread::spawn({
		let manager = manager.clone();
		move || manager.acquire(&ProductId::for_test("a.dot"))
	});
	entered_rx.recv().expect("engine never ran");

	// The reference is gone and the manager knows it, but the engine is
	// still inside the `Start` it was handed, so the `Stop` waits its turn
	// instead of overtaking on this thread.
	std::thread::spawn({
		let manager = manager.clone();
		move || manager.release(&ProductId::for_test("a.dot"))
	})
	.join()
	.expect("stop thread panicked");
	assert_eq!(seen(), vec![WorkerTransition::Start]);
	assert_eq!(manager.count(&ProductId::for_test("a.dot")), 0);

	manager.acquire(&ProductId::for_test("a.dot"));
	assert_eq!(seen(), vec![WorkerTransition::Start]);

	gate_tx.send(()).expect("engine gone");
	starting.join().expect("start thread panicked");
	assert_eq!(
		seen(),
		vec![WorkerTransition::Start, WorkerTransition::Stop, WorkerTransition::Start,]
	);
}

/// Counts every transition it is handed, from any thread.
#[derive(Default)]
struct Counter {
	delivered: Mutex<usize>,
}

impl Counter {
	fn delivered(&self) -> usize {
		*self.delivered.lock().expect("counter mutex poisoned")
	}
}

impl WorkerEngine for Counter {
	fn start(&self, _product_id: &ProductId, _: Arc<WorkerAttempt>) {
		*self.delivered.lock().expect("counter mutex poisoned") += 1;
	}

	fn stop(&self, _product_id: &ProductId, _attempt_id: u64) {
		*self.delivered.lock().expect("counter mutex poisoned") += 1;
	}
}

#[test]
fn a_reference_taken_before_the_engine_is_reported_once_it_arrives() {
	let manager = manager();
	// A host that counts before it listens still owns the reference, so
	// the transition has to survive the wait rather than be dropped: the
	// count never crosses zero again to produce a second one.
	manager.acquire(&ProductId::for_test("a.dot"));

	let recorder = Arc::new(Recorder::default());
	assert!(manager.install_engine(recorder.clone()));
	assert_eq!(recorder.seen(), vec![("a.dot".to_string(), WorkerTransition::Start)]);

	manager.release(&ProductId::for_test("a.dot"));
	assert_eq!(
		recorder.seen(),
		vec![
			("a.dot".to_string(), WorkerTransition::Start),
			("a.dot".to_string(), WorkerTransition::Stop),
		]
	);
}

/// Nothing stays queued once the manager falls quiet, however two threads
/// crossing zero at the same time interleaved.
///
/// This covers the window between a drain finding the queue empty and
/// giving up its claim on delivery. A transition queued inside that window
/// finds a drain apparently still in progress, so unless the claim is
/// dropped under the same lock that found the queue empty, nothing is left
/// to deliver it. Later traffic would hide that by draining it late, so
/// each round is checked while both threads are idle. The interleaving is
/// the scheduler's, so a regression fails this often rather than always.
#[test]
fn nothing_stays_queued_once_the_manager_falls_quiet() {
	const ROUNDS: usize = 5_000;
	const THREADS: usize = 2;

	let manager = manager();
	let counter = Arc::new(Counter::default());
	assert!(manager.install_engine(counter.clone()));

	// Both threads run each round together and the round is checked only
	// after both are done, so a transition left queued is not drained by
	// the next round's traffic before the check sees it missing.
	let start = Arc::new(std::sync::Barrier::new(THREADS + 1));
	let finished = Arc::new(std::sync::Barrier::new(THREADS + 1));
	let threads: Vec<_> = (0..THREADS)
		.map(|index| {
			let manager = manager.clone();
			let start = start.clone();
			let finished = finished.clone();
			std::thread::spawn(move || {
				// One product per thread, so each round owes exactly one
				// `Start` and one `Stop` per thread whatever the order.
				let product_id = ProductId::for_test(&format!("product-{index}.dot"));
				for _ in 0..ROUNDS {
					start.wait();
					manager.acquire(&product_id);
					manager.release(&product_id);
					finished.wait();
				}
			})
		})
		.collect();

	for round in 1..=ROUNDS {
		start.wait();
		finished.wait();
		assert_eq!(
			counter.delivered(),
			round * THREADS * 2,
			"a transition was still queued at the end of round {round}"
		);
	}
	for thread in threads {
		thread.join().expect("worker thread panicked");
	}
}

/// Observer that panics on startup and records the subsequent stop.
struct PanicsOnStart {
	seen: Mutex<Vec<WorkerTransition>>,
}

impl WorkerEngine for PanicsOnStart {
	fn start(&self, _product_id: &ProductId, _: Arc<WorkerAttempt>) {
		panic!("engine panics on its first call");
	}

	fn stop(&self, _product_id: &ProductId, _attempt_id: u64) {
		self.seen.lock().expect("recorder mutex poisoned").push(WorkerTransition::Stop);
	}
}

#[test]
fn a_panicking_start_releases_its_scoped_claim() {
	let product = ProductId::for_test("a.dot");
	let (config, _) = crate::test_support::runtime_config(product.as_str());
	let services = crate::runtime::RuntimeServices::new(
		crate::test_support::stub_platform(),
		config.host.host_info,
		config.stack,
		Spawner::for_test(),
	);
	let engine = Arc::new(PanicsOnStart { seen: Mutex::new(Vec::new()) });
	assert!(services.workers().install_engine(engine.clone()));

	let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
		let _hold = crate::WorkerHold::acquire(&services, &product);
	}));
	assert!(unwound.is_err(), "the start panic reaches the caller");
	let stops = engine.seen.lock().unwrap().clone();
	assert_eq!(
		(services.workers().count(&product), stops),
		(0, vec![WorkerTransition::Stop]),
		"an interrupted acquisition must release its demand and deliver its stop"
	);
}

#[test]
fn an_older_crash_or_backoff_cannot_restart_a_replacement() {
	let (manager, recorder) = observed();
	let product = ProductId::for_test("retry.dot");
	let attempt = || current(&manager, &product);
	manager.acquire(&product);
	let first = attempt();
	exited(&manager, &product, first, 0);
	let waiting = attempt();
	assert_eq!(exited(&manager, &product, waiting, 1), Some(1_000));
	manager.release(&product);
	let stopped = recorder.seen();
	manager.restart(&product, waiting);
	assert_eq!(recorder.seen(), stopped);

	manager.acquire(&product);
	assert_eq!(
		exited(&manager, &product, attempt(), 2),
		None,
		"the last release ends the crash run"
	);
	let replacement = attempt();
	assert_eq!(exited(&manager, &product, replacement, 3), Some(1_000));
	let before = recorder.seen();
	manager.restart(&product, waiting);
	assert_eq!(exited(&manager, &product, first, 4), None);
	assert_eq!(recorder.seen(), before);
	manager.restart(&product, replacement);
	manager.restart(&product, replacement);
	assert_ne!(attempt(), replacement);
	assert_eq!(recorder.seen().len(), before.len() + 1);
}

struct TestTransport(Box<dyn Fn() + Send + Sync>);

impl WorkerTransport for TestTransport {
	fn close(&self) {
		(self.0)();
	}
}

fn transport() -> Arc<TestTransport> {
	Arc::new(TestTransport(Box::new(|| {})))
}

fn open(
	manager: &WorkerManager,
	attempt: &WorkerAttempt,
) -> Result<Arc<WorkerExecution>, WorkerOpenError> {
	manager.open_execution(attempt, |execution| Ok((execution.clone(), transport())))
}

#[test]
fn readiness_and_late_reports_follow_the_same_attempt_through_reload() {
	use WorkerState::{Idle, Pending, Running};

	let (manager, engine) = observed();
	let product = ProductId::for_test("card.dot");
	let mut states = manager.observe(&product);
	manager.acquire(&product);
	let first = engine.latest();
	let other = super::new(crate::Spawner::for_test());
	assert_eq!(open(&other, &first), Err(WorkerOpenError::WrongHost));
	let closes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
	let on_close = closes.clone();
	let manager_during_close = manager.clone();
	let old = manager
		.open_execution::<_, WorkerOpenError>(&first.as_ref().clone(), |execution| {
			let resource = TestTransport(Box::new(move || {
				assert!(
					manager_during_close.is_unlocked(),
					"closing a transport can call back into the host"
				);
				on_close.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
			}));
			Ok((execution.clone(), Arc::new(resource)))
		})
		.unwrap();
	assert_eq!(open(&manager, &first), Err(WorkerOpenError::AlreadyOpened));
	assert!(old.connected());
	assert!(first.module_started());
	manager.reload(&product);
	assert_eq!(closes.load(std::sync::atomic::Ordering::Relaxed), 1);
	let second = engine.latest();
	let current = open(&manager, &second).expect("replacement opens its own execution");
	assert!(!old.is_current(), "a retained execution is revoked as soon as its attempt retires");
	assert_eq!(open(&manager, &first), Err(WorkerOpenError::Closed));
	assert!(!old.connected());
	assert!(!first.failed("late failure"));
	assert!(second.module_started());
	assert!(current.connected());
	assert!(current.disconnected());
	assert!(current.connected());
	manager.release(&product);
	assert!(!current.is_current());
	manager.shutdown();
	let seen = futures::executor::block_on(futures::StreamExt::collect::<Vec<_>>(&mut states));
	assert_eq!(
		seen,
		[
			Idle,
			Pending,
			Running(old),
			Pending,
			Running(current.clone()),
			Pending,
			Running(current),
			Idle
		]
	);
}

#[test]
fn an_open_that_fails_retires_its_reservation_and_retries_the_claim() {
	let (manager, engine) = observed();
	let product = ProductId::for_test("card.dot");
	manager.acquire(&product);
	let failed = engine.latest();
	let result =
		manager.open_execution::<(), WorkerOpenError>(&failed, |_| Err(WorkerOpenError::Closed));
	assert_eq!(result, Err(WorkerOpenError::Closed));
	assert_eq!(open(&manager, &failed), Err(WorkerOpenError::Closed));
	let retry = engine.latest();
	assert_ne!(failed.id(), retry.id());
	assert_eq!(open(&manager, &retry).unwrap().product(), &product);
}

#[test]
fn an_expired_deadline_can_only_fail_its_own_wait_for_a_connection() {
	let (manager, engine) = observed();
	let product = ProductId::for_test("card.dot");
	manager.acquire(&product);
	let first = engine.latest();
	let execution = open(&manager, &first).unwrap();
	first.module_started();
	execution.connected();
	execution.disconnected();
	assert!(
		manager
			.fail(&product, first.id(), "delayed startup timer", Some(0), 0)
			.is_none()
	);
	assert!(execution.is_current());
	assert!(manager.fail(&product, first.id(), "reconnect timeout", Some(1), 0).is_some());
	assert!(!execution.is_current());
	let replacement = open(&manager, &engine.latest()).unwrap();
	assert!(manager.fail(&product, first.id(), "late reconnect timer", Some(1), 1).is_none());
	assert!(replacement.is_current());
}

#[test]
fn observing_an_idle_product_releases_previous_cancelled_observations() {
	let (manager, _) = observed();
	let product = ProductId::for_test("card.dot");
	let observation = manager.observe(&product);
	drop(observation);
	let _next = manager.observe(&ProductId::for_test("other.dot"));
	assert!(!manager.ledger().observers.contains(&product));
}

#[test]
fn shutdown_finishes_observations_after_disposing_the_worker() {
	struct Engine(Mutex<mpsc::UnboundedReceiver<WorkerState>>);
	impl WorkerEngine for Engine {
		fn start(&self, _: &ProductId, _: Arc<WorkerAttempt>) {}
		fn stop(&self, _: &ProductId, _: u64) {
			let mut states = self.0.lock().unwrap();
			assert_eq!(
				[states.try_recv(), states.try_recv(), states.try_recv(), states.try_recv()],
				[
					Ok(WorkerState::Idle),
					Ok(WorkerState::Pending),
					Ok(WorkerState::Idle),
					Err(mpsc::TryRecvError::Empty)
				]
			);
		}
	}
	let manager = manager();
	let product = ProductId::for_test("card.dot");
	let engine = Arc::new(Engine(Mutex::new(manager.observe(&product))));
	assert!(manager.install_engine(engine.clone()));
	manager.acquire(&product);
	manager.shutdown();
	assert_eq!(engine.0.lock().unwrap().try_recv(), Err(mpsc::TryRecvError::Closed));
}
