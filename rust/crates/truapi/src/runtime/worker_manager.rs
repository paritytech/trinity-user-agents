//! The lifecycle of a host's product workers.

mod execution;
mod readiness;
mod worker_hold;

use core::time::Duration;
use futures::channel::mpsc;
use std::{
	collections::{HashMap, VecDeque},
	sync::{Arc, Mutex, MutexGuard, OnceLock, Weak},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::native::{ExecutionCallbacks, HostRejection, NativeProductExecution};
#[cfg(target_arch = "wasm32")]
use crate::wasm::WasmProductRuntime;
use crate::{BackgroundTask, Spawner, platform::ProductId, time::Backoff};
pub use execution::{
	WorkerChatRooms, WorkerConnection, WorkerExecution, WorkerTransport, prepare_actions,
	report_transport_closed, revocation,
};
use readiness::{Observers, Readiness};
pub use readiness::{WorkerAttempt, WorkerObserver, WorkerOpenError, WorkerState};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsValue;
pub use worker_hold::WorkerHold;

/// Launches the product worker requested by the core.
///
/// Engine callbacks run outside the manager lock and may call back into the attempt.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export(foreign))]
pub trait WorkerEngine: Send + Sync {
	/// Begin startup and return its cancellation handle promptly so other launches can proceed.
	///
	/// The engine owns cleanup until it returns the launch to the manager.
	fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch>;
}

/// The engine-owned resources for one start, including startup still in progress.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export(foreign))]
pub trait WorkerLaunch: Send + Sync {
	/// Cancel startup and dispose this launch. The core calls this once, after `start` returns.
	fn stop(&self);
}

/// Opens the platform transport for an engine that runs outside the core.
///
/// A host engine, such as a WebView or a Web Worker, holds only its [`WorkerAttempt`] and
/// reaches its host through this. An engine inside the core holds its host and calls
/// [`WorkerManager::open_execution`] itself. The associated types describe the platform's
/// channel and error contract.
pub trait WorkerExecutionOpener: Send + Sync {
	/// Host callbacks for the platform channel.
	type Callbacks;
	/// The owning handle returned to the worker engine.
	type Execution;
	/// Failure reported to the engine when the transport cannot open.
	type Error;

	/// Reserve the attempt's execution and attach its platform transport.
	fn open(
		&self,
		attempt: &WorkerAttempt,
		callbacks: Self::Callbacks,
	) -> Result<Self::Execution, Self::Error>;
}

/// The native host opens a WebSocket endpoint for the engine.
#[cfg(not(target_arch = "wasm32"))]
pub type BoundWorkerOpener = dyn WorkerExecutionOpener<
		Callbacks = ExecutionCallbacks,
		Execution = Arc<NativeProductExecution>,
		Error = HostRejection,
	>;

/// The Wasm host opens a frame channel for the engine.
#[cfg(target_arch = "wasm32")]
pub type BoundWorkerOpener =
	dyn WorkerExecutionOpener<Callbacks = JsValue, Execution = WasmProductRuntime, Error = JsValue>;

/// Host notifications about a claimed worker's repeated failures.
pub trait WorkerCrashObserver: Send + Sync {
	/// The worker reached its third consecutive failure in the current crash run.
	fn worker_crashing(&self, product_id: &ProductId, crashes: u32);
}

const CRASH_RUN_WINDOW_MS: u64 = 60_000;
const RESTART_BACKOFF_FIRST: Duration = Duration::from_secs(1);
const RESTART_BACKOFF_LONGEST: Duration = Duration::from_mins(5);
const CRASH_NOTICE_AFTER: u32 = 3;
const STARTUP_DEADLINE: Duration = Duration::from_secs(90);

enum LedgerEvent {
	Start(ProductId, u64),
	Stop(u64),
	Crashing(ProductId, u32),
}

/// Why a worker attempt is retired.
#[derive(derive_more::Display)]
pub enum WorkerFailure<'a> {
	/// The engine reported the failure, in its own words.
	#[display("{}", crate::logging::HostText::new(_0))]
	Engine(&'a str),
	/// The engine closed the transport of a running worker.
	#[display("worker transport closed")]
	TransportClosed,
	/// The host could not build the transport.
	#[display("worker transport setup failed")]
	TransportSetup,
	/// The worker did not become ready before the startup deadline.
	#[display("worker startup timed out")]
	Timeout,
}

enum Retry {
	Now,
	After(Duration),
}

struct CrashRun {
	crashes: u32,
	backoff: Backoff,
}

#[derive(Default)]
struct Demand {
	count: usize,
	attempt_id: u64,
	readiness: Option<Readiness>,
	timer: Option<BackgroundTask>,
	running_since_ms: Option<u64>,
	crash_run: Option<CrashRun>,
}

impl Demand {
	fn finish_running(&mut self, now: u64) {
		if let Some(since) = self.running_since_ms.take() &&
			now.saturating_sub(since) > CRASH_RUN_WINDOW_MS
		{
			self.crash_run = None;
		}
	}

	fn state(&self) -> WorkerState {
		self.readiness
			.as_ref()
			.and_then(Readiness::running)
			.map_or(WorkerState::Pending, |execution| WorkerState::Running {
				execution: execution.clone(),
			})
	}
}

/// Holding a second reference across start lets shutdown dispose other workers immediately,
/// even when the engine calls back into shutdown before returning from this start.
#[derive(Default)]
struct StartedWorker {
	execution: OnceLock<Arc<WorkerExecution>>,
	launch: OnceLock<Arc<dyn WorkerLaunch>>,
}

impl Drop for StartedWorker {
	fn drop(&mut self) {
		if let Some(execution) = self.execution.get() {
			execution::close(execution);
		}
		if let Some(launch) = self.launch.get() {
			launch.stop();
		}
	}
}

#[derive(Default)]
struct WorkerLedger {
	references: HashMap<ProductId, Demand>,
	started: HashMap<u64, Arc<StartedWorker>>,
	last_attempt_id: u64,
	observers: Observers,
	closed: bool,
	pending: VecDeque<LedgerEvent>,
	draining: bool,
}

impl WorkerLedger {
	fn start(&mut self, product: &ProductId) {
		self.last_attempt_id += 1;
		let id = self.last_attempt_id;
		let demand = self.references.get_mut(product).expect("start requires demand");
		demand.timer.take();
		demand.attempt_id = id;
		demand.running_since_ms = None;
		demand.readiness = Some(Readiness::default());
		self.pending.push_back(LedgerEvent::Start(product.clone(), id));
	}

	fn current(&mut self, product: &ProductId, id: u64) -> Option<&mut Demand> {
		self.references
			.get_mut(product)
			.filter(|demand| demand.attempt_id == id && demand.readiness.is_some())
	}

	fn awaiting_retry(&mut self, product: &ProductId, id: u64) -> Option<&mut Demand> {
		self.references
			.get_mut(product)
			.filter(|demand| demand.attempt_id == id && demand.readiness.is_none())
	}

	fn state(&self, product: &ProductId) -> WorkerState {
		self.references.get(product).map_or(WorkerState::Idle, Demand::state)
	}

	fn retire(&mut self, product: &ProductId) {
		let demand = self.references.get_mut(product).expect("retiring a claimed worker");
		let was_running = matches!(demand.state(), WorkerState::Running { .. });
		if demand.readiness.take().is_some() {
			demand.timer.take();
			self.pending.push_back(LedgerEvent::Stop(demand.attempt_id));
		}
		if was_running {
			self.observers.send(product, WorkerState::Pending);
		}
	}
}

/// One manager per host for demand, readiness, observation and retries.
pub struct WorkerManager {
	ledger: Mutex<WorkerLedger>,
	opener: OnceLock<Weak<BoundWorkerOpener>>,
	engine: OnceLock<Arc<dyn WorkerEngine>>,
	crash_observer: OnceLock<Arc<dyn WorkerCrashObserver>>,
	spawner: Spawner,
	startup_deadline: Duration,
	now_ms: fn() -> u64,
}

impl WorkerManager {
	/// Create a manager whose deadlines and retries run on the host's executor.
	pub fn new(spawner: Spawner) -> Arc<Self> {
		Self::new_with_timing(spawner, STARTUP_DEADLINE, crate::current_unix_millis)
	}

	fn new_with_timing(
		spawner: Spawner,
		startup_deadline: Duration,
		now_ms: fn() -> u64,
	) -> Arc<Self> {
		Arc::new(Self {
			ledger: Mutex::default(),
			opener: OnceLock::new(),
			engine: OnceLock::new(),
			crash_observer: OnceLock::new(),
			spawner,
			startup_deadline,
			now_ms,
		})
	}

	/// Install the platform callbacks for this manager.
	///
	/// Only an engine outside the core opens through `opener`. Bind the opener first because
	/// a queued start may open an execution before installation returns.
	///
	/// # Panics
	///
	/// The host must install each callback once.
	pub fn install_host_engine(
		self: &Arc<Self>,
		opener: Arc<BoundWorkerOpener>,
		engine: Arc<dyn WorkerEngine>,
		crash_observer: Option<Arc<dyn WorkerCrashObserver>>,
	) {
		if let Some(observer) = crash_observer {
			assert!(self.set_crash_observer(observer), "a host installs its crash observer once");
		}
		assert!(
			self.opener.set(Arc::downgrade(&opener)).is_ok(),
			"a host binds its worker opener once"
		);
		assert!(self.install_engine(engine), "a host installs its worker engine once");
	}

	fn ledger(&self) -> MutexGuard<'_, WorkerLedger> {
		self.ledger.lock().expect("worker ledger mutex poisoned")
	}

	/// Follow a product from its current state through each change until shutdown.
	pub fn observe(&self, product: &ProductId) -> mpsc::UnboundedReceiver<WorkerState> {
		let (sender, receiver) = mpsc::unbounded();
		let mut ledger = self.ledger();
		let _ = sender.unbounded_send(ledger.state(product));
		if !ledger.closed {
			ledger.observers.register(product, sender);
		}
		receiver
	}

	/// Deliver the product's worker states to `observer` until the returned task is dropped.
	pub fn observe_with(
		&self,
		product: &ProductId,
		observer: Arc<dyn WorkerObserver>,
	) -> BackgroundTask {
		use futures::StreamExt;

		let mut states = self.observe(product);
		self.spawner.create_task(async move {
			while let Some(state) = states.next().await {
				observer.changed(state);
			}
			observer.finished();
		})
	}

	/// Build and attach the transport for a start issued by this manager.
	///
	/// Every execution opens here: a platform opener calls it for an engine outside the core,
	/// and an engine inside the core calls it with its own transport. A resource created
	/// after retirement is closed before this call returns.
	pub fn open_execution<T, E>(
		&self,
		attempt: &WorkerAttempt,
		build: impl FnOnce(&Arc<WorkerExecution>) -> Result<(T, Arc<dyn WorkerTransport>), E>,
	) -> Result<T, E>
	where
		E: From<WorkerOpenError>,
	{
		if !attempt.belongs_to(self) {
			return Err(WorkerOpenError::WrongHost.into());
		}
		let execution = {
			let mut ledger = self.ledger();
			let demand =
				ledger.current(attempt.product(), attempt.id()).ok_or(WorkerOpenError::Closed)?;
			let execution =
				demand.readiness.as_mut().expect("current worker is active").reserve(attempt)?;
			let started = ledger.started.get(&attempt.id()).expect("engine received this attempt");
			assert!(
				started.execution.set(execution.clone()).is_ok(),
				"an attempt reserves one execution"
			);
			execution
		};
		let (result, transport) = build(&execution).inspect_err(|_| {
			attempt.report_failure(WorkerFailure::TransportSetup);
		})?;
		if execution::attach_transport(&execution, transport) {
			Ok(result)
		} else {
			Err(WorkerOpenError::Closed.into())
		}
	}

	/// The current availability of the worker.
	pub fn state(&self, product: &ProductId) -> WorkerState {
		self.ledger().state(product)
	}

	/// Hold the product's worker. Its first consumer starts an attempt.
	///
	/// Returns false after shutdown, when the worker is not held.
	fn acquire(self: &Arc<Self>, product: &ProductId) -> bool {
		{
			let mut ledger = self.ledger();
			if ledger.closed {
				return false;
			}
			let demand = ledger.references.entry(product.clone()).or_default();
			demand.count += 1;
			if demand.count > 1 {
				return true;
			}
			ledger.start(product);
			ledger.observers.send(product, WorkerState::Pending);
		}
		self.drain();
		true
	}

	/// Release one consumer's hold. The last release disposes the worker.
	fn release(self: &Arc<Self>, product: &ProductId) {
		{
			let mut ledger = self.ledger();
			let Some(demand) = ledger.references.get_mut(product) else { return };
			demand.count -= 1;
			if demand.count > 0 {
				return;
			}
			let demand = ledger.references.remove(product).expect("last worker hold");
			if demand.readiness.is_some() {
				ledger.pending.push_back(LedgerEvent::Stop(demand.attempt_id));
			}
			drop(demand);
			ledger.observers.send(product, WorkerState::Idle);
		}
		self.drain();
	}

	fn fail(
		self: &Arc<Self>,
		product: &ProductId,
		id: u64,
		reason: WorkerFailure<'_>,
		deadline: Option<u64>,
	) -> Option<Retry> {
		let now = (self.now_ms)();
		let wait = {
			let mut ledger = self.ledger();
			let demand = ledger.current(product, id)?;
			if deadline.is_some_and(|generation| {
				!demand.readiness.as_ref().is_some_and(|readiness| readiness.waiting(generation))
			}) {
				return None;
			}
			let (crashes, wait) = Self::record_crash(demand, now);
			ledger.retire(product);
			if crashes == CRASH_NOTICE_AFTER {
				ledger.pending.push_back(LedgerEvent::Crashing(product.clone(), crashes));
			}
			if matches!(wait, Retry::Now) {
				ledger.start(product);
			}
			wait
		};
		tracing::warn!(%product, %reason, "a worker attempt failed");
		self.drain();
		if let Retry::After(wait) = wait {
			let manager = Arc::downgrade(self);
			let target = product.clone();
			let task = self.spawner.create_task(async move {
				futures_timer::Delay::new(wait).await;
				if let Some(manager) = manager.upgrade() {
					manager.restart(&target, id);
				}
			});
			if let Some(demand) = self.ledger().awaiting_retry(product, id) {
				demand.timer = Some(task);
			}
		}
		Some(wait)
	}

	fn record_crash(demand: &mut Demand, now: u64) -> (u32, Retry) {
		demand.finish_running(now);
		let run = demand.crash_run.get_or_insert_with(|| CrashRun {
			crashes: 0,
			backoff: Backoff::new(RESTART_BACKOFF_FIRST, RESTART_BACKOFF_LONGEST),
		});
		run.crashes = run.crashes.saturating_add(1);
		(
			run.crashes,
			if run.crashes == 1 { Retry::Now } else { Retry::After(run.backoff.next_pause()) },
		)
	}

	fn restart(self: &Arc<Self>, product: &ProductId, id: u64) {
		{
			let mut ledger = self.ledger();
			if ledger.awaiting_retry(product, id).is_none() {
				return;
			}
			ledger.start(product);
		}
		self.drain();
	}

	fn arm_deadline(self: &Arc<Self>, product: &ProductId, id: u64, generation: u64) {
		let weak = Arc::downgrade(self);
		let target = product.clone();
		let after = self.startup_deadline;
		let task = self.spawner.create_task(async move {
			futures_timer::Delay::new(after).await;
			if let Some(manager) = weak.upgrade() {
				manager.fail(&target, id, WorkerFailure::Timeout, Some(generation));
			}
		});
		let mut ledger = self.ledger();
		if let Some(demand) = ledger.current(product, id) &&
			demand.readiness.as_ref().is_some_and(|readiness| readiness.waiting(generation))
		{
			demand.timer = Some(task);
		}
	}

	/// Replace a claimed worker after an update, preserving its consumers.
	pub fn reload(self: &Arc<Self>, product: &ProductId) {
		{
			let mut ledger = self.ledger();
			let Some(demand) = ledger.references.get_mut(product) else { return };
			demand.crash_run = None;
			ledger.retire(product);
			ledger.start(product);
		}
		self.drain();
	}

	/// Stop the attempt whose authority was revoked without scheduling a crash retry.
	#[cfg(not(target_arch = "wasm32"))]
	pub(crate) fn revoke_attempt(self: &Arc<Self>, product: &ProductId, id: u64) {
		{
			let mut ledger = self.ledger();
			let Some(demand) = ledger.current(product, id) else { return };
			demand.crash_run = None;
			ledger.retire(product);
		}
		self.drain();
	}

	/// Dispose every worker, finish observations and refuse subsequent claims.
	pub fn shutdown(&self) {
		let (started, observers) = {
			let mut ledger = self.ledger();
			ledger.closed = true;
			for (product, demand) in core::mem::take(&mut ledger.references) {
				drop(demand);
				ledger.observers.send(&product, WorkerState::Idle);
			}
			ledger.pending.clear();
			(core::mem::take(&mut ledger.started), core::mem::take(&mut ledger.observers))
		};
		drop(started);
		drop(observers);
	}

	/// Install the host's optional crash observer once. Install it before the engine to
	/// receive notices from starts queued during host construction.
	#[must_use]
	pub fn set_crash_observer(&self, observer: Arc<dyn WorkerCrashObserver>) -> bool {
		self.crash_observer.set(observer).is_ok()
	}

	/// Install the engine once and deliver requests queued before installation.
	#[must_use]
	pub fn install_engine(self: &Arc<Self>, engine: Arc<dyn WorkerEngine>) -> bool {
		if self.engine.set(engine).is_err() {
			return false;
		}
		self.drain();
		true
	}

	/// Serialize engine calls without holding the ledger lock across a host callback.
	fn drain(self: &Arc<Self>) {
		let Some(engine) = self.engine.get() else { return };
		{
			let mut ledger = self.ledger();
			if ledger.draining {
				return;
			}
			ledger.draining = true;
		}
		let mut guard = DrainGuard { manager: self, armed: true };
		loop {
			let mut ledger = self.ledger();
			match ledger.pending.pop_front() {
				Some(LedgerEvent::Start(product, id)) => {
					let Some(generation) = ledger
						.current(&product, id)
						.and_then(|demand| demand.readiness.as_ref()?.pending_generation())
					else {
						continue;
					};
					let started = Arc::new(StartedWorker::default());
					ledger.started.insert(id, started.clone());
					drop(ledger);
					self.arm_deadline(&product, id, generation);
					let attempt = readiness::issue(product, id, Arc::downgrade(self));
					let launch = engine.start(attempt);
					assert!(started.launch.set(launch).is_ok(), "a start returns one launch");
				},
				Some(LedgerEvent::Stop(id)) => {
					let started = ledger.started.remove(&id);
					drop(ledger);
					drop(started);
				},
				Some(LedgerEvent::Crashing(product, crashes)) => {
					drop(ledger);
					if let Some(observer) = self.crash_observer.get() {
						observer.worker_crashing(&product, crashes);
					}
				},
				None => {
					ledger.draining = false;
					guard.armed = false;
					return;
				},
			}
		}
	}

	/// The number of claims for this product.
	#[cfg(test)]
	pub fn count(&self, product: &ProductId) -> usize {
		self.ledger().references.get(product).map_or(0, |demand| demand.count)
	}

	/// Whether the manager is timing this attempt's current run.
	#[cfg(test)]
	pub fn ran(&self, product: &ProductId) -> bool {
		self.ledger()
			.references
			.get(product)
			.is_some_and(|demand| demand.running_since_ms.is_some())
	}

	/// Whether an engine callback can acquire the worker ledger.
	#[cfg(test)]
	pub fn is_unlocked(&self) -> bool {
		self.ledger.try_lock().is_ok()
	}
}

struct DrainGuard<'a> {
	manager: &'a WorkerManager,
	armed: bool,
}

impl Drop for DrainGuard<'_> {
	fn drop(&mut self) {
		if self.armed {
			self.manager.ledger().draining = false;
		}
	}
}

#[cfg(test)]
mod tests;
