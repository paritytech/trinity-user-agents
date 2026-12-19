//! Readiness reports and observations for an individual worker attempt.

use std::{
	collections::HashMap,
	sync::{Arc, Weak},
};

use futures::channel::mpsc;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::wasm_bindgen;

use super::{BoundWorkerOpener, WorkerExecution, WorkerFailure, WorkerManager, execution};
use crate::ProductId;

/// The availability of a product's worker to its consumers.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum WorkerState {
	/// The product has no worker claims.
	Idle,
	/// A consumer is waiting for its worker to become available.
	Pending,
	/// The identified attempt has started its module and has a live connection.
	Running {
		/// The consumer handle for this attempt.
		execution: Arc<WorkerExecution>,
	},
}

/// Receives worker states in order, or one ready execution for a claim waiting to use it.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export(rust, foreign))]
pub trait WorkerObserver: Send + Sync + 'static {
	/// A reconnect publishes `Running` again after the worker went pending.
	fn changed(&self, state: WorkerState);
	/// The observation has ended.
	fn finished(&self);
}

/// The engine's capability to open one execution and report the outcome of its start.
#[derive(Clone, Debug)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Object))]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct WorkerAttempt {
	product: ProductId,
	id: u64,
	manager: Weak<WorkerManager>,
}

/// Why the core refused to open a worker transport.
#[derive(Debug, PartialEq, thiserror::Error)]
#[must_use]
pub enum WorkerOpenError {
	/// The engine tried to use a start with a different host.
	#[error("worker attempt belongs to a different host")]
	WrongHost,
	/// This start was superseded, released or shut down.
	#[error("worker attempt is closed")]
	Closed,
	/// This start already reserved its one execution.
	#[error("worker execution was already opened")]
	AlreadyOpened,
}

#[cfg(target_arch = "wasm32")]
impl From<WorkerOpenError> for wasm_bindgen::JsValue {
	fn from(error: WorkerOpenError) -> Self {
		Self::from_str(&error.to_string())
	}
}

/// A readiness change from the engine or one of its connections.
pub enum Signal {
	/// The transport is installed.
	Attached,
	/// The engine loaded the module.
	ModuleStarted,
	/// Whether a live socket remains.
	Connected(bool),
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl WorkerAttempt {
	/// The identity used to route messages to this attempt.
	#[cfg_attr(target_arch = "wasm32", wasm_bindgen(getter))]
	pub fn id(&self) -> u64 {
		self.id
	}
}

#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl WorkerAttempt {
	/// Report that the engine started this attempt's module.
	#[cfg_attr(target_arch = "wasm32", wasm_bindgen(js_name = moduleStarted))]
	pub fn module_started(&self) -> bool {
		report(self, || Some(Signal::ModuleStarted))
	}

	/// Retire this attempt and retry it while demand remains.
	pub fn failed(&self, reason: &str) -> bool {
		self.report_failure(WorkerFailure::Engine(reason))
	}
}

/// Bind the start callback to the identity allocated by this manager.
pub fn issue(product: ProductId, id: u64, manager: Weak<WorkerManager>) -> Arc<WorkerAttempt> {
	Arc::new(WorkerAttempt { product, id, manager })
}

impl WorkerAttempt {
	/// Retire the issuing manager's current attempt and apply its retry policy.
	///
	/// Returns false for a retired attempt or a host that has shut down.
	pub fn report_failure(&self, reason: WorkerFailure<'_>) -> bool {
		self.manager()
			.is_some_and(|manager| manager.fail(&self.product, self.id, reason, None).is_some())
	}

	/// Upgrade the issuing host for this attempt's platform open operation.
	///
	/// Returns `Closed` when the host or its installed opener is unavailable.
	pub fn opener(&self) -> Result<Arc<BoundWorkerOpener>, WorkerOpenError> {
		self.manager()
			.and_then(|manager| manager.opener.get()?.upgrade())
			.ok_or(WorkerOpenError::Closed)
	}

	/// The execution this attempt reserved, while the attempt is current.
	#[cfg(test)]
	pub fn reserved_execution(&self) -> Option<Arc<WorkerExecution>> {
		let manager = self.manager()?;
		manager
			.ledger()
			.current(&self.product, self.id)?
			.readiness
			.as_ref()?
			.execution
			.clone()
	}

	/// Whether `manager` issued this attempt.
	pub fn belongs_to(&self, manager: &WorkerManager) -> bool {
		core::ptr::eq(self.manager.as_ptr(), manager)
	}

	/// The product the engine was asked to start.
	pub fn product(&self) -> &ProductId {
		&self.product
	}

	/// The issuing manager, or `None` once its host has shut down.
	pub fn manager(&self) -> Option<Arc<WorkerManager>> {
		self.manager.upgrade()
	}
}

/// Apply a readiness change only while its attempt is current.
pub fn report(attempt: &WorkerAttempt, update: impl FnOnce() -> Option<Signal>) -> bool {
	attempt
		.manager()
		.is_some_and(|manager| manager.report_readiness(attempt, update))
}

impl WorkerManager {
	fn report_readiness(
		self: &Arc<Self>,
		attempt: &WorkerAttempt,
		update: impl FnOnce() -> Option<Signal>,
	) -> bool {
		let mut ledger = self.ledger();
		let Some(demand) = ledger.current(&attempt.product, attempt.id) else { return false };
		let readiness = demand.readiness.as_mut().expect("current worker is active");
		let was_running = readiness.running().is_some();
		match update() {
			Some(Signal::Attached) => readiness.attached = true,
			Some(Signal::ModuleStarted) if !was_running => readiness.module_started = true,
			Some(Signal::Connected(connected)) => readiness.connected = connected,
			Some(Signal::ModuleStarted) | None => return false,
		}
		if let Some(execution) = readiness.running() {
			let funding =
				execution::live_socket(execution).and_then(|socket| socket.select_funding());
			#[cfg(not(target_arch = "wasm32"))]
			let sockets = execution::live_sockets(execution);
			if !was_running {
				let execution = execution.clone();
				demand.running_since_ms = Some((self.now_ms)());
				demand.timer.take();
				ledger.observers.send(&attempt.product, WorkerState::Running { execution });
			}
			drop(ledger);
			#[cfg(not(target_arch = "wasm32"))]
			crate::host_core::WorkerSocket::product_rooms_ready(&sockets);
			if let Some(connection) = funding {
				connection.resume_funding();
			}
		} else if was_running {
			readiness.generation += 1;
			let generation = readiness.generation;
			demand.finish_running((self.now_ms)());
			ledger.observers.send(&attempt.product, WorkerState::Pending);
			drop(ledger);
			self.arm_deadline(&attempt.product, attempt.id, generation);
		}
		true
	}
}

/// What an attempt has reported so far, and the execution it reserved.
#[derive(Default)]
pub struct Readiness {
	execution: Option<Arc<WorkerExecution>>,
	attached: bool,
	module_started: bool,
	connected: bool,
	generation: u64,
}

impl Drop for Readiness {
	fn drop(&mut self) {
		if let Some(execution) = &self.execution {
			execution::revoke(execution);
		}
	}
}

impl Readiness {
	/// Reserve the attempt's one execution.
	///
	/// Fails with `AlreadyOpened` on a second call.
	pub fn reserve(
		&mut self,
		attempt: &WorkerAttempt,
	) -> Result<Arc<WorkerExecution>, WorkerOpenError> {
		if self.execution.is_some() {
			return Err(WorkerOpenError::AlreadyOpened);
		}
		let execution = execution::new(attempt.clone());
		self.execution = Some(execution.clone());
		Ok(execution)
	}

	/// The execution, once the worker runs.
	///
	/// That needs its transport attached, its module started and a live connection.
	pub fn running(&self) -> Option<&Arc<WorkerExecution>> {
		if self.attached && self.module_started && self.connected {
			self.execution.as_ref()
		} else {
			None
		}
	}

	/// The generation of the wait in progress, or `None` while the worker runs.
	pub fn pending_generation(&self) -> Option<u64> {
		self.running().is_none().then_some(self.generation)
	}

	/// Whether the wait that `generation` identifies is still in progress.
	pub fn waiting(&self, generation: u64) -> bool {
		self.pending_generation() == Some(generation)
	}
}

/// The listeners following each product's worker state.
#[derive(Default)]
pub struct Observers(HashMap<ProductId, Vec<mpsc::UnboundedSender<WorkerState>>>);

impl Observers {
	/// Deliver `state` to the product's listeners, dropping the ones that went away.
	pub fn send(&mut self, product: &ProductId, state: WorkerState) {
		if let Some(listeners) = self.0.get_mut(product) {
			listeners.retain(|listener| listener.unbounded_send(state.clone()).is_ok());
			if listeners.is_empty() {
				self.0.remove(product);
			}
		}
	}

	/// Add a listener for the product and forget the cancelled listeners of every product.
	pub fn register(&mut self, product: &ProductId, listener: mpsc::UnboundedSender<WorkerState>) {
		self.0.retain(|_, listeners| {
			listeners.retain(|listener| !listener.is_closed());
			!listeners.is_empty()
		});
		self.0.entry(product.clone()).or_default().push(listener);
	}

	/// Whether the product has a listener.
	#[cfg(test)]
	pub fn contains(&self, product: &ProductId) -> bool {
		self.0.contains_key(product)
	}
}
