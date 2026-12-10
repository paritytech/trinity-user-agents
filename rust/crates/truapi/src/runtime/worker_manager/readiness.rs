//! Readiness reports and observations for an individual worker attempt.

use std::{
	collections::HashMap,
	sync::{Arc, Weak},
};

use futures::channel::mpsc;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::wasm_bindgen;

use super::{BoundWorkerOpener, WorkerExecution, WorkerFailure, WorkerManager};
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

/// Receives the current state at registration and each subsequent change in order.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export(rust, foreign))]
pub trait WorkerObserver: Send + Sync + 'static {
	/// A new live connection can publish `Running` again for the same attempt.
	fn changed(&self, state: WorkerState);
	/// The session has delivered its last state.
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

#[derive(PartialEq)]
enum Signal {
	Attached,
	ModuleStarted,
	Connected,
	Disconnected,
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
		self.report(Signal::ModuleStarted, Some)
	}

	/// Retire this attempt and retry it while demand remains.
	pub fn failed(&self, reason: &str) -> bool {
		self.report_failure(WorkerFailure::Engine(reason))
	}
}

impl WorkerAttempt {
	/// Bind the start callback to the identity allocated by this manager.
	pub fn new(product: ProductId, id: u64, manager: Weak<WorkerManager>) -> Arc<Self> {
		Arc::new(Self { product, id, manager })
	}

	/// Retire the issuing manager's current attempt and apply its retry policy.
	///
	/// Returns false for a retired attempt or a host that has shut down.
	pub fn report_failure(&self, reason: WorkerFailure<'_>) -> bool {
		self.manager().is_some_and(|manager| {
			manager
				.fail(&self.product, self.id, reason, None, crate::current_unix_millis())
				.is_some()
		})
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

	/// Count the transport as attached once `install` has stored it.
	///
	/// Returns false for a retired attempt, or when `install` refuses.
	pub fn attach(&self, install: impl FnOnce() -> bool) -> bool {
		self.report(Signal::Attached, |connected| install().then_some(connected))
	}

	/// Record a connection opening or closing.
	///
	/// `update` answers whether any connection is live afterwards, or `None` to leave readiness
	/// as it was. Returns false for a retired attempt or an ignored report.
	pub fn connection_changed(
		&self,
		connected: bool,
		update: impl FnOnce() -> Option<bool>,
	) -> bool {
		let signal = if connected { Signal::Connected } else { Signal::Disconnected };
		self.report(signal, |_| update())
	}

	/// The product the engine was asked to start.
	pub fn product(&self) -> &ProductId {
		&self.product
	}

	/// The issuing manager, or `None` once its host has shut down.
	pub fn manager(&self) -> Option<Arc<WorkerManager>> {
		self.manager.upgrade()
	}

	fn report(&self, signal: Signal, connection: impl FnOnce(bool) -> Option<bool>) -> bool {
		self.manager()
			.is_some_and(|manager| manager.report_readiness(self, signal, connection))
	}
}

impl WorkerManager {
	fn report_readiness(
		self: &Arc<Self>,
		attempt: &WorkerAttempt,
		signal: Signal,
		connection: impl FnOnce(bool) -> Option<bool>,
	) -> bool {
		let mut ledger = self.ledger();
		let Some(demand) = ledger.current(&attempt.product, attempt.id) else { return false };
		let readiness = demand.readiness.as_mut().expect("current worker is active");
		let was_running = readiness.running().is_some();
		if was_running && signal == Signal::ModuleStarted {
			return false;
		}
		let expected = match signal {
			Signal::Attached | Signal::ModuleStarted => readiness.connected,
			Signal::Connected => true,
			Signal::Disconnected => false,
		};
		let Some(connected) = connection(expected) else { return false };
		readiness.attached |= signal == Signal::Attached;
		readiness.connected = connected;
		readiness.module_started |= signal == Signal::ModuleStarted;
		if let Some(execution) = readiness.running() {
			if !was_running || signal == Signal::Connected {
				let execution = execution.clone();
				demand.ran = true;
				demand.deadline.take();
				ledger.observers.send(&attempt.product, WorkerState::Running { execution });
			}
		} else if was_running {
			readiness.generation += 1;
			let generation = readiness.generation;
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
			execution.revocation().store(true, core::sync::atomic::Ordering::Release);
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
		let execution = WorkerExecution::new(attempt.clone());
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
