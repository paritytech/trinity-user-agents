//! Manages the native worker attempts requested by the shared ledger.

use std::sync::{Arc, Weak};

use parking_lot::{MappedMutexGuard, Mutex, MutexGuard};

use super::{engine::NativeWorkerEngine, registry::Signal, session::Session};
use crate::{
	host_logic::worker::WorkerLedger,
	native::runtime::{HostCallbacks, NativeTrUApiHostRuntime},
	platform::ProductId,
};

/// Owns the native attempts and readiness of the workers requested by the shared ledger.
pub struct WorkerManager {
	runtime: Weak<NativeTrUApiHostRuntime>,
	session: Mutex<Option<Session>>,
}

impl WorkerManager {
	/// Create the runtime's worker manager with the engine that runs its attempts.
	pub fn new(
		runtime: Weak<NativeTrUApiHostRuntime>,
		callbacks: Arc<dyn HostCallbacks>,
		worker_engine: Arc<dyn NativeWorkerEngine>,
	) -> Self {
		Self { runtime, session: Mutex::new(Some(Session::new(callbacks, worker_engine))) }
	}

	/// Hold the native runtime while delivering a ledger transition.
	pub fn runtime(&self) -> Option<Arc<NativeTrUApiHostRuntime>> {
		self.runtime.upgrade()
	}

	/// Lock the active session until the host ends it.
	pub fn session(&self) -> Option<MappedMutexGuard<'_, Session>> {
		MutexGuard::try_map(self.session.lock(), Option::as_mut).ok()
	}

	#[cfg(test)]
	pub fn session_is_unlocked(&self) -> bool {
		self.session.try_lock().is_some()
	}

	/// Lock the session while this attempt still serves the product's demand.
	pub fn current(
		&self,
		ledger: &WorkerLedger,
		product_id: &ProductId,
		id: u64,
	) -> Option<MappedMutexGuard<'_, Session>> {
		let session = self.session()?;
		ledger.is_current(product_id, id).then_some(session)
	}

	/// Apply a readiness signal and tell the ledger when the attempt can serve calls.
	pub fn ready(
		&self,
		ledger: &WorkerLedger,
		product: &ProductId,
		id: u64,
		signal: Signal,
	) -> bool {
		let Some(mut session) = self.current(ledger, product, id) else { return false };
		let used = session.registry.ready(product, signal);
		if session.registry.is_running(product) {
			ledger.running(product, id);
		}
		used
	}

	/// Dispose the session's workers with the manager unlocked, so the engine can call back.
	pub fn end_session(&self) {
		let session = self.session.lock().take();
		drop(session);
	}
}
