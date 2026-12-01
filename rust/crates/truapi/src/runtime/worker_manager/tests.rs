use std::sync::Weak;

use super::*;

/// Observer recording every transition in delivery order.
#[derive(Default)]
struct Recorder {
	seen: Mutex<Vec<(String, WorkerTransition)>>,
	crashing: Mutex<Vec<(String, u32)>>,
}

impl Recorder {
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

impl WorkerPlatform for Recorder {
	fn start_worker(&self, product_id: &ProductId, _attempt_id: u64) {
		self.record(product_id, WorkerTransition::Start);
	}

	fn stop_worker(&self, product_id: &ProductId) {
		self.record(product_id, WorkerTransition::Stop);
	}

	fn worker_crashing(&self, product_id: &ProductId, crashes: u32) {
		self.crashing
			.lock()
			.expect("recorder mutex poisoned")
			.push((product_id.to_string(), crashes));
	}
}

/// The attempt serving `product`, or one the manager never issued when nothing holds it.
fn current(manager: &WorkerManager, product: &ProductId) -> u64 {
	manager.ledger().references.get(product).map_or(0, |demand| demand.attempt_id)
}

fn observed() -> (WorkerManager, Arc<Recorder>) {
	let manager = WorkerManager::default();
	let recorder = Arc::new(Recorder::default());
	assert!(manager.install_platform(recorder.clone()));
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
	assert_eq!(manager.exited(&product, current(&manager, &product), 0), None);
	assert!(recorder.seen().is_empty(), "a worker nothing needs stays stopped");
	manager.acquire(&product);
	manager.acquire(&product);
	assert_eq!(manager.exited(&product, current(&manager, &product), 0), None, "restarted at once");
	assert_eq!(manager.count(&product), 2, "the references stand");
	manager.release(&product);
	manager.release(&product);
	assert_eq!(
		recorder.seen(),
		vec![
			("a.dot".to_string(), WorkerTransition::Start),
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
	let (manager, recorder) = observed();
	let product = ProductId::for_test("a.dot");
	manager.acquire(&product);
	let exited = |now_ms| {
		let attempt = current(&manager, &product);
		manager.running(&product, attempt);
		manager.exited(&product, attempt, now_ms)
	};
	let waits: Vec<_> = (0..12).map(|n| exited(n * 10)).collect();
	let waiting = current(&manager, &product);
	let restarts_before = recorder.seen().len();
	manager.restart(&product, waiting);
	manager.restart(&product, waiting);
	let quiet = CRASH_RUN_WINDOW_MS + 1;
	let after_quiet = exited(11 * 10 + quiet);
	manager.running(&product, waiting);
	let never_ran = manager.exited(&product, current(&manager, &product), 11 * 10 + 2 * quiet);

	assert_eq!(
		(
			waits,
			recorder.seen().len() - restarts_before,
			after_quiet,
			never_ran,
			recorder.crashing.lock().expect("recorder mutex poisoned").clone()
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
			vec![("a.dot".to_string(), CRASH_NOTICE_AFTER)]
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
	let exited = |now_ms| manager.exited(&product, current(&manager, &product), now_ms);
	assert_eq!((exited(0), exited(1)), (None, Some(1_000)), "the second crash of a run waits");
	manager.reload(&product);
	assert_eq!(exited(2), None, "the reloaded worker's first crash restarts at once");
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

impl WorkerPlatform for Reentrant {
	fn start_worker(&self, _product_id: &ProductId, _attempt_id: u64) {
		self.seen.lock().expect("recorder mutex poisoned").push(WorkerTransition::Start);
	}

	fn stop_worker(&self, product_id: &ProductId) {
		self.seen.lock().expect("recorder mutex poisoned").push(WorkerTransition::Stop);
		if core::mem::take(&mut *self.reenter_on_stop.lock().expect("gate mutex poisoned")) {
			let manager = self.manager.upgrade().expect("manager outlives its platform");
			manager.acquire(product_id);
			manager.release(product_id);
		}
	}
}

#[test]
fn a_reentrant_call_from_the_platform_does_not_deadlock() {
	let manager = Arc::new(WorkerManager::default());
	let platform = Arc::new(Reentrant {
		manager: Arc::downgrade(&manager),
		seen: Mutex::new(Vec::new()),
		reenter_on_stop: Mutex::new(true),
	});
	assert!(manager.install_platform(platform.clone()));

	manager.acquire(&ProductId::for_test("a.dot"));
	manager.release(&ProductId::for_test("a.dot"));

	// The nested pair runs while the outer `Stop` is still on the stack, so
	// its own `Start`/`Stop` are delivered after it, by the outer drain.
	assert_eq!(
		*platform.seen.lock().expect("recorder mutex poisoned"),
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
	seen: Mutex<Vec<WorkerTransition>>,
	entered: std::sync::mpsc::SyncSender<()>,
	gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl WorkerPlatform for Gated {
	fn start_worker(&self, _product_id: &ProductId, _attempt_id: u64) {
		self.seen.lock().expect("recorder mutex poisoned").push(WorkerTransition::Start);
		let gate = self.gate.lock().expect("gate mutex poisoned").take();
		let Some(gate) = gate else {
			return;
		};
		self.entered.send(()).expect("test thread gone");
		gate.recv().expect("test thread gone");
	}

	fn stop_worker(&self, _product_id: &ProductId) {
		self.seen.lock().expect("recorder mutex poisoned").push(WorkerTransition::Stop);
	}
}

#[test]
fn a_transition_still_being_reported_holds_back_the_next_one() {
	let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
	let (gate_tx, gate_rx) = std::sync::mpsc::sync_channel(1);
	let manager = Arc::new(WorkerManager::default());
	let platform = Arc::new(Gated {
		seen: Mutex::new(Vec::new()),
		entered: entered_tx,
		gate: Mutex::new(Some(gate_rx)),
	});
	assert!(manager.install_platform(platform.clone()));
	let seen = || platform.seen.lock().expect("recorder mutex poisoned").clone();

	let starting = std::thread::spawn({
		let manager = manager.clone();
		move || manager.acquire(&ProductId::for_test("a.dot"))
	});
	entered_rx.recv().expect("platform never ran");

	// The reference is gone and the manager knows it, but the platform is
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

	gate_tx.send(()).expect("platform gone");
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

impl WorkerPlatform for Counter {
	fn start_worker(&self, _product_id: &ProductId, _attempt_id: u64) {
		*self.delivered.lock().expect("counter mutex poisoned") += 1;
	}

	fn stop_worker(&self, _product_id: &ProductId) {
		*self.delivered.lock().expect("counter mutex poisoned") += 1;
	}
}

#[test]
fn a_reference_taken_before_the_platform_is_reported_once_it_arrives() {
	let manager = WorkerManager::default();
	// A host that counts before it listens still owns the reference, so
	// the transition has to survive the wait rather than be dropped: the
	// count never crosses zero again to produce a second one.
	manager.acquire(&ProductId::for_test("a.dot"));

	let recorder = Arc::new(Recorder::default());
	assert!(manager.install_platform(recorder.clone()));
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

	let manager = Arc::new(WorkerManager::default());
	let counter = Arc::new(Counter::default());
	assert!(manager.install_platform(counter.clone()));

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

impl WorkerPlatform for PanicsOnStart {
	fn start_worker(&self, _product_id: &ProductId, _attempt_id: u64) {
		panic!("platform panics on its first call");
	}

	fn stop_worker(&self, _product_id: &ProductId) {
		self.seen.lock().expect("recorder mutex poisoned").push(WorkerTransition::Stop);
	}
}

#[test]
fn a_panicking_delivery_still_lets_a_later_transition_through() {
	let manager = Arc::new(WorkerManager::default());
	let platform = Arc::new(PanicsOnStart { seen: Mutex::new(Vec::new()) });
	assert!(manager.install_platform(platform.clone()));

	let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
		manager.acquire(&ProductId::for_test("a.dot"));
	}));
	assert!(unwound.is_err(), "the panic should propagate to acquire");

	// A later transition still reaches the platform: the drain flag was
	// reset despite the earlier delivery unwinding.
	manager.release(&ProductId::for_test("a.dot"));
	assert_eq!(
		*platform.seen.lock().expect("recorder mutex poisoned"),
		vec![WorkerTransition::Stop]
	);
	assert_eq!(manager.count(&ProductId::for_test("a.dot")), 0);
}

#[test]
fn an_older_crash_or_backoff_cannot_restart_a_replacement() {
	let (manager, recorder) = observed();
	let product = ProductId::for_test("retry.dot");
	let attempt = || current(&manager, &product);
	manager.acquire(&product);
	let first = attempt();
	manager.exited(&product, first, 0);
	let waiting = attempt();
	assert_eq!(manager.exited(&product, waiting, 1), Some(1_000));
	manager.release(&product);
	let stopped = recorder.seen();
	manager.restart(&product, waiting);
	assert_eq!(recorder.seen(), stopped);

	manager.acquire(&product);
	assert_eq!(manager.exited(&product, attempt(), 2), None, "the last release ends the crash run");
	let replacement = attempt();
	assert_eq!(manager.exited(&product, replacement, 3), Some(1_000));
	let before = recorder.seen();
	manager.restart(&product, waiting);
	assert_eq!(manager.exited(&product, first, 4), None);
	assert_eq!(recorder.seen(), before);
	manager.restart(&product, replacement);
	manager.restart(&product, replacement);
	assert_ne!(attempt(), replacement);
	assert_eq!(recorder.seen().len(), before.len() + 1);
}
