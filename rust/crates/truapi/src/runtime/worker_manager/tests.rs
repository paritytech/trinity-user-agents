use std::{cell::Cell, sync::Weak};

use super::*;
use crate::test_support::WorkerTransition;

/// Observer recording every transition in delivery order.
#[derive(Default)]
struct Recorder {
	seen: Arc<Mutex<Vec<(String, WorkerTransition)>>>,
	latest: Mutex<Option<Arc<WorkerAttempt>>>,
}

impl Recorder {
	fn latest(&self) -> Arc<WorkerAttempt> {
		self.latest.lock().unwrap().clone().expect("engine received a start")
	}

	fn seen(&self) -> Vec<(String, WorkerTransition)> {
		self.seen.lock().expect("recorder mutex poisoned").clone()
	}
}

impl WorkerEngine for Recorder {
	fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
		let product = attempt.product().to_string();
		*self.latest.lock().unwrap() = Some(attempt);
		let seen = self.seen.clone();
		seen.lock().unwrap().push((product.clone(), WorkerTransition::Start));
		Arc::new(move || seen.lock().unwrap().push((product.clone(), WorkerTransition::Stop)))
	}
}

/// The attempt serving `product`, or one the manager never issued when nothing holds it.
fn current(manager: &WorkerManager, product: &ProductId) -> u64 {
	manager.ledger().references.get(product).map_or(0, |demand| demand.attempt_id)
}

thread_local! {
	static NOW_MS: Cell<u64> = const { Cell::new(0) };
}

fn manager() -> Arc<WorkerManager> {
	WorkerManager::new_with_timing(Spawner::with_test_scheduler(|_| {}), STARTUP_DEADLINE, || {
		NOW_MS.get()
	})
}

fn exited(
	manager: &Arc<WorkerManager>,
	product: &ProductId,
	attempt: u64,
	now: u64,
) -> Option<u64> {
	NOW_MS.set(now);
	match manager.fail(product, attempt, WorkerFailure::Engine("test crash"), None) {
		Some(Retry::After(wait)) => Some(wait.as_millis() as u64),
		Some(Retry::Now) | None => None,
	}
}

/// Runs the engine's latest attempt from `up_ms` and crashes it at `exit_ms`.
fn run_then_crash(
	manager: &Arc<WorkerManager>,
	recorder: &Recorder,
	up_ms: u64,
	exit_ms: u64,
) -> Option<u64> {
	NOW_MS.set(up_ms);
	let attempt = recorder.latest();
	let execution = open(manager, &attempt).expect("fresh attempt");
	attempt.module_started();
	execution.connected();
	exited(manager, attempt.product(), attempt.id(), exit_ms)
}

fn observed() -> (Arc<WorkerManager>, Arc<Recorder>) {
	let manager = manager();
	let recorder = Arc::new(Recorder::default());
	assert!(manager.install_engine(recorder.clone()), "a manager accepts its first engine");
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
// host hears it is not working on the run's third crash; a worker that
// stayed up for a minute starts a new run.
#[test]
fn a_worker_that_keeps_crashing_backs_off_and_the_host_is_told() {
	struct Host {
		manager: Weak<WorkerManager>,
		notices: Mutex<Vec<(ProductId, u32)>>,
	}
	impl WorkerCrashObserver for Host {
		fn worker_crashing(&self, product: &ProductId, crashes: u32) {
			assert!(
				self.manager.upgrade().unwrap().is_unlocked(),
				"a crash observer can call back into the manager"
			);
			self.notices.lock().unwrap().push((product.clone(), crashes));
		}
	}

	let manager = manager();
	let product = ProductId::for_test("a.dot");
	manager.acquire(&product);
	let host = Arc::new(Host { manager: Arc::downgrade(&manager), notices: Mutex::default() });
	assert!(manager.set_crash_observer(host.clone()), "a manager accepts its first crash observer");
	let recorder = Arc::new(Recorder::default());
	assert!(manager.install_engine(recorder.clone()), "a manager accepts its first engine");
	let waits: Vec<_> = (0..12)
		.map(|n| {
			let attempt = current(&manager, &product);
			manager.restart(&product, attempt);
			run_then_crash(&manager, &recorder, n * 10, n * 10)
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
	let healthy = CRASH_RUN_WINDOW_MS + 1;
	let after_healthy = run_then_crash(&manager, &recorder, 11 * 10, 11 * 10 + healthy);
	assert!(!old.module_started(), "a replaced attempt cannot report a start for its successor");
	let never_ran = exited(&manager, &product, current(&manager, &product), 11 * 10 + 2 * healthy);

	assert_eq!(
		(
			waits,
			starts() - restarts_before,
			after_healthy,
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

// The wait before a restart is not time the worker stayed up, so a worker that crashes as soon
// as it runs stays in its run however long it waited.
#[test]
fn the_wait_before_a_restart_does_not_end_the_run_of_crashes() {
	let (manager, recorder) = observed();
	let product = ProductId::for_test("a.dot");
	manager.acquire(&product);
	let crash = |up_ms, exit_ms| run_then_crash(&manager, &recorder, up_ms, exit_ms);
	let first_crashes = (crash(0, 0), crash(0, 1));
	manager.restart(&product, current(&manager, &product));
	let after_wait = CRASH_RUN_WINDOW_MS + 1;

	assert_eq!(
		(first_crashes, crash(after_wait, after_wait + 1)),
		((None, Some(1_000)), Some(2_000))
	);
}

fn running_after_one_crash() -> (Arc<WorkerManager>, Arc<WorkerExecution>) {
	let (manager, engine) = observed();
	let product = ProductId::for_test("a.dot");
	manager.acquire(&product);
	assert_eq!(run_then_crash(&manager, &engine, 0, 0), None);

	let attempt = engine.latest();
	let execution = open(&manager, &attempt).unwrap();
	attempt.module_started();
	execution.connected();
	(manager, execution)
}

#[test]
fn waiting_to_reconnect_does_not_end_the_run_of_crashes() {
	let retry_after_disconnect = |running_ms| {
		let (manager, execution) = running_after_one_crash();
		NOW_MS.set(running_ms);
		execution.disconnected();
		NOW_MS.set(running_ms + 90_000);
		let retry =
			manager.fail(execution.product(), execution.id(), WorkerFailure::Timeout, Some(1));
		match retry.expect("the deadline must fail the disconnected worker") {
			Retry::Now => Duration::ZERO,
			Retry::After(wait) => wait,
		}
	};

	assert_eq!(retry_after_disconnect(2_000), RESTART_BACKOFF_FIRST);
	assert_eq!(retry_after_disconnect(CRASH_RUN_WINDOW_MS + 1), Duration::ZERO);
}

#[test]
fn reconnecting_starts_a_fresh_interval_of_healthy_time() {
	let (manager, execution) = running_after_one_crash();
	NOW_MS.set(35_000);
	execution.disconnected();
	NOW_MS.set(36_000);
	execution.connected();

	assert_eq!(exited(&manager, execution.product(), execution.id(), 71_000), Some(1_000));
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
fn a_pending_retry_does_not_keep_its_manager_alive() {
	use futures::FutureExt;

	let (schedule, tasks) = std::sync::mpsc::channel();
	let manager = WorkerManager::new(Spawner::with_test_scheduler(move |task| {
		schedule.send(task).expect("the test executor must receive worker tasks");
	}));
	let recorder = Arc::new(Recorder::default());
	assert!(manager.install_engine(recorder.clone()), "the engine receives starts");
	let product = ProductId::for_test("a.dot");
	manager.acquire(&product);
	assert!(recorder.latest().failed("first crash"), "the first crash restarts immediately");
	tasks.try_iter().for_each(drop);
	assert!(recorder.latest().failed("second crash"), "another crash schedules a retry");
	let retry = tasks.try_recv().expect("the second crash must schedule a delayed retry");
	let owner = Arc::downgrade(&manager);
	drop(manager);

	assert!(owner.upgrade().is_none(), "a pending retry must not keep the host's manager alive");
	assert_eq!(retry.now_or_never(), Some(()), "the timer must end with the claim");
	assert_eq!(
		recorder.seen(),
		vec![
			(product.to_string(), WorkerTransition::Start),
			(product.to_string(), WorkerTransition::Stop),
			(product.to_string(), WorkerTransition::Start),
			(product.to_string(), WorkerTransition::Stop),
		],
		"the queued retry cannot start a third worker after the manager is dropped"
	);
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
	seen: Arc<Mutex<Vec<WorkerTransition>>>,
	/// Cleared after the one re-entrant pair, so the pair it produces does
	/// not produce another.
	reenter_on_stop: Arc<Mutex<bool>>,
}

impl WorkerEngine for Reentrant {
	fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
		self.seen.lock().unwrap().push(WorkerTransition::Start);
		let seen = self.seen.clone();
		let reenter = self.reenter_on_stop.clone();
		let manager = self.manager.clone();
		Arc::new(move || {
			seen.lock().unwrap().push(WorkerTransition::Stop);
			if core::mem::take(&mut *reenter.lock().unwrap()) {
				let manager = manager.upgrade().expect("manager outlives its engine");
				manager.acquire(attempt.product());
				manager.release(attempt.product());
			}
		})
	}
}

#[test]
fn a_reentrant_call_from_the_engine_does_not_deadlock() {
	let manager = manager();
	let engine = Arc::new(Reentrant {
		manager: Arc::downgrade(&manager),
		seen: Arc::default(),
		reenter_on_stop: Arc::new(Mutex::new(true)),
	});
	assert!(manager.install_engine(engine.clone()), "a manager accepts its first engine");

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
	seen: Arc<Mutex<Vec<WorkerTransition>>>,
	entered: std::sync::mpsc::SyncSender<()>,
	gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl WorkerEngine for Gated {
	fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
		self.seen.lock().expect("recorder mutex poisoned").push(WorkerTransition::Start);
		let seen = self.seen.clone();
		let launch = Arc::new(move || seen.lock().unwrap().push(WorkerTransition::Stop));
		let gate = self.gate.lock().expect("gate mutex poisoned").take();
		let Some(gate) = gate else {
			return launch;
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
		launch
	}
}

#[test]
fn a_transition_still_being_reported_holds_back_the_next_one() {
	let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
	let (gate_tx, gate_rx) = std::sync::mpsc::sync_channel(1);
	let manager = manager();
	let engine = Arc::new(Gated {
		manager: Arc::downgrade(&manager),
		seen: Arc::default(),
		entered: entered_tx,
		gate: Mutex::new(Some(gate_rx)),
	});
	assert!(manager.install_engine(engine.clone()), "a manager accepts its first engine");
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
	delivered: Arc<Mutex<usize>>,
}

impl Counter {
	fn delivered(&self) -> usize {
		*self.delivered.lock().expect("counter mutex poisoned")
	}
}

impl WorkerEngine for Counter {
	fn start(&self, _: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
		*self.delivered.lock().unwrap() += 1;
		let delivered = self.delivered.clone();
		Arc::new(move || *delivered.lock().unwrap() += 1)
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
	assert!(manager.install_engine(recorder.clone()), "a manager accepts its first engine");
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
	assert!(manager.install_engine(counter.clone()), "a manager accepts its first engine");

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

#[test]
fn a_panicking_start_releases_its_scoped_claim() {
	#[derive(Default)]
	struct Engine {
		started: Mutex<bool>,
		stops: Arc<Mutex<Vec<u64>>>,
	}
	impl WorkerEngine for Engine {
		fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
			if !core::mem::replace(&mut *self.started.lock().unwrap(), true) {
				panic!("engine panics on its first call");
			}
			let stops = self.stops.clone();
			Arc::new(move || stops.lock().unwrap().push(attempt.id()))
		}
	}

	let product = ProductId::for_test("a.dot");
	let (config, _) = crate::test_support::runtime_config(product.as_str());
	let services = crate::runtime::RuntimeServices::new(
		crate::test_support::stub_platform(),
		config.host.host_info,
		config.stack,
		Spawner::for_test(),
	);
	let engine = Arc::new(Engine::default());
	assert!(
		services.workers().install_engine(engine.clone()),
		"a manager accepts its first engine"
	);

	let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
		let _hold = crate::WorkerHold::acquire(&services, &product);
	}));
	assert!(unwound.is_err(), "the start panic reaches the caller");
	assert_eq!(services.workers().count(&product), 0);
	let hold = crate::WorkerHold::acquire(&services, &product).unwrap();
	let replacement = current(services.workers(), &product);
	drop(hold);
	assert_eq!(engine.stops.lock().unwrap().as_slice(), [replacement]);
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

fn open(
	manager: &WorkerManager,
	attempt: &WorkerAttempt,
) -> Result<Arc<WorkerExecution>, WorkerOpenError> {
	manager.open_execution(attempt, |execution| {
		Ok((execution.clone(), Arc::new(TestTransport(Box::new(|| {})))))
	})
}

#[test]
fn an_attempt_and_its_execution_can_outlive_the_manager() {
	let (manager, engine) = observed();
	let owner = Arc::downgrade(&manager);
	manager.acquire(&ProductId::for_test("card.dot"));
	let attempt = engine.latest();
	let execution = open(&manager, &attempt).expect("the current attempt can open an execution");

	drop(manager);

	assert!(owner.upgrade().is_none(), "retaining worker handles must not keep the manager alive");
	assert!(!execution.is_current(), "dropping the manager revokes its executions");
	assert!(!attempt.module_started(), "late startup cannot publish a running worker");
	assert!(!attempt.failed("late failure"), "late failure cannot schedule a retry");
}

#[test]
fn readiness_and_late_reports_follow_the_same_attempt_through_reload() {
	use WorkerState::{Idle, Pending, Running};

	let (manager, engine) = observed();
	let product = ProductId::for_test("card.dot");
	let mut states = manager.observe(&product);
	manager.acquire(&product);
	let first = engine.latest();
	let other = WorkerManager::new(crate::Spawner::for_test());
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
	assert!(old.connected(), "a current execution accepts its connection");
	assert!(first.module_started(), "a current attempt accepts its module start");
	manager.reload(&product);
	assert_eq!(
		engine.seen(),
		[
			(product.to_string(), WorkerTransition::Start),
			(product.to_string(), WorkerTransition::Stop),
			(product.to_string(), WorkerTransition::Start),
		],
		"reload must stop the previous launch before starting the replacement"
	);
	assert_eq!(closes.load(std::sync::atomic::Ordering::Relaxed), 1);
	let second = engine.latest();
	let current = open(&manager, &second).expect("replacement opens its own execution");
	assert!(!old.is_current(), "a retained execution is revoked as soon as its attempt retires");
	assert_eq!(open(&manager, &first), Err(WorkerOpenError::Closed));
	assert!(!old.connected(), "a retired execution cannot report a connection");
	assert!(!first.failed("late failure"), "a retired attempt cannot fail its replacement");
	assert!(second.module_started(), "the replacement accepts its own module start");
	assert!(current.connected(), "the replacement execution accepts its connection");
	assert!(current.disconnected(), "a running execution can lose its connection");
	assert!(current.connected(), "an execution that lost its connection can reconnect");
	manager.release(&product);
	assert!(!current.is_current(), "the last release revokes the execution");
	manager.shutdown();
	let seen = futures::executor::block_on(futures::StreamExt::collect::<Vec<_>>(&mut states));
	assert_eq!(
		seen,
		[
			Idle,
			Pending,
			Running { execution: old },
			Pending,
			Running { execution: current.clone() },
			Pending,
			Running { execution: current },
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
		manager.fail(&product, first.id(), WorkerFailure::Timeout, Some(0)).is_none(),
		"the deadline of a wait that already ended cannot fail the attempt"
	);
	assert!(execution.is_current(), "a deadline from an earlier wait leaves the execution serving");
	assert!(
		manager.fail(&product, first.id(), WorkerFailure::Timeout, Some(1)).is_some(),
		"the deadline of the wait in progress fails its attempt"
	);
	assert!(!execution.is_current(), "a timed out attempt revokes its execution");
	let replacement = open(&manager, &engine.latest()).unwrap();
	assert!(
		manager.fail(&product, first.id(), WorkerFailure::Timeout, Some(1)).is_none(),
		"a retired attempt's deadline cannot fail its replacement"
	);
	assert!(
		replacement.is_current(),
		"the replacement keeps serving after the retired attempt's deadline"
	);
}

#[test]
fn observing_an_idle_product_releases_previous_cancelled_observations() {
	let (manager, _) = observed();
	let product = ProductId::for_test("card.dot");
	let observation = manager.observe(&product);
	drop(observation);
	let _next = manager.observe(&ProductId::for_test("other.dot"));
	assert!(
		!manager.ledger().observers.contains(&product),
		"the next observation forgets a dropped observer of an idle product"
	);
}

#[test]
fn shutdown_finishes_observations_after_disposing_the_worker() {
	struct Engine(Arc<Mutex<mpsc::UnboundedReceiver<WorkerState>>>);
	impl WorkerEngine for Engine {
		fn start(&self, _: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
			let states = self.0.clone();
			Arc::new(move || {
				let mut states = states.lock().unwrap();
				assert_eq!(
					[states.try_recv(), states.try_recv(), states.try_recv(), states.try_recv()],
					[
						Ok(WorkerState::Idle),
						Ok(WorkerState::Pending),
						Ok(WorkerState::Idle),
						Err(mpsc::TryRecvError::Empty)
					]
				);
			})
		}
	}
	let manager = manager();
	let product = ProductId::for_test("card.dot");
	let engine = Arc::new(Engine(Arc::new(Mutex::new(manager.observe(&product)))));
	assert!(manager.install_engine(engine.clone()), "a manager accepts its first engine");
	manager.acquire(&product);
	manager.shutdown();
	assert_eq!(engine.0.lock().unwrap().try_recv(), Err(mpsc::TryRecvError::Closed));
}

/// A consumer that outlives the session learns its claim is dead instead of
/// waiting on a worker that never starts.
#[test]
fn a_hold_is_refused_after_shutdown() {
	let product = ProductId::for_test("a.dot");
	let (config, _) = crate::test_support::runtime_config(product.as_str());
	let services = crate::runtime::RuntimeServices::new(
		crate::test_support::stub_platform(),
		config.host.host_info,
		config.stack,
		Spawner::for_test(),
	);
	services.workers().shutdown();
	assert_eq!(
		crate::WorkerHold::acquire(&services, &product).err(),
		Some(worker_hold::WorkerHoldError::ShutDown)
	);
}

#[test]
fn a_start_that_takes_too_long_is_stopped_and_retried() {
	let manager = WorkerManager::new_with_timing(
		Spawner::for_test(),
		Duration::from_millis(50),
		crate::current_unix_millis,
	);
	let recorder = Arc::new(Recorder::default());
	assert!(manager.install_engine(recorder.clone()), "a manager accepts its first engine");
	manager.acquire(&ProductId::for_test("a.dot"));
	crate::test_support::wait_until(
		|| recorder.seen().len() >= 3,
		"the attempt that never ran was replaced once its deadline passed",
	);
	assert_eq!(
		recorder.seen()[..3],
		[
			("a.dot".to_string(), WorkerTransition::Start),
			("a.dot".to_string(), WorkerTransition::Stop),
			("a.dot".to_string(), WorkerTransition::Start),
		]
	);
}
