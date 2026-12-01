//! Runs the worker manager's native attempts on the session's engine.

use std::sync::{Arc, Weak};

use parking_lot::{MappedMutexGuard, Mutex, MutexGuard};

use super::{
	attempt::StartedAttempt,
	engine::NativeWorkerEngine,
	registry::{Registry, Removed},
	session::Session,
};
use crate::{
	WorkerPlatform,
	native::runtime::{HostCallbacks, NativeTrUApiHostRuntime},
	platform::ProductId,
	runtime::worker_manager::{self, NativeWorkerHost},
};

/// Owns the session registry and runs its attempts through the native engine.
pub struct NativeWorkerPlatform {
	host: Weak<NativeTrUApiHostRuntime>,
	session: Mutex<Option<Session>>,
}

impl NativeWorkerHost for NativeTrUApiHostRuntime {
	type Platform = NativeWorkerPlatform;
}

impl NativeWorkerPlatform {
	/// Attach the native session after its host can accept engine callbacks.
	pub fn install(
		host: &Arc<NativeTrUApiHostRuntime>,
		callbacks: Arc<dyn HostCallbacks>,
		engine: Arc<dyn NativeWorkerEngine>,
	) {
		let platform = Self {
			host: Arc::downgrade(host),
			session: Mutex::new(Some(Session::new(callbacks, engine))),
		};
		assert!(worker_manager::install_native_platform(host.workers(), platform));
	}

	/// Lock the session until shutdown takes it.
	pub fn session(&self) -> Option<MappedMutexGuard<'_, Session>> {
		MutexGuard::try_map(self.session.lock(), Option::as_mut).ok()
	}

	#[cfg(test)]
	pub fn session_is_unlocked(&self) -> bool {
		self.session.try_lock().is_some()
	}

	/// Dispose the session outside its lock so the engine can call back during teardown.
	pub fn end_session(&self) {
		let session = self.session.lock().take();
		drop(session);
	}

	fn stop_attempt(
		&self,
		product_id: &ProductId,
		remove: fn(&mut Registry, &ProductId) -> Option<Removed>,
	) {
		let Some(_host) = self.host.upgrade() else { return };
		let removed =
			self.session().and_then(|mut session| remove(&mut session.registry, product_id));
		if let Some(removed) = removed {
			removed.stop();
		}
	}
}

impl WorkerPlatform for NativeWorkerPlatform {
	fn start_worker(&self, product_id: &ProductId, id: u64) {
		let Some(host) = self.host.upgrade() else { return };
		let (previous, started) = {
			let Some(mut session) = host.workers().current(product_id, id) else {
				return;
			};
			let started = Arc::new(StartedAttempt::new(
				session.worker_engine.clone(),
				product_id.clone(),
				id,
				Arc::downgrade(&host),
			));
			let timeout = started.deadline(&host, session.startup_deadline);
			// A stop racing startup must reach the engine after its start call returns.
			let previous = session.registry.begin(product_id, timeout, started.clone());
			(previous, started)
		};
		if let Some(previous) = previous {
			previous.stop();
		}
		started.start();
	}

	fn prepare_reload(&self, product_id: &ProductId) {
		self.stop_attempt(product_id, Registry::prepare_restart);
	}

	fn stop_worker(&self, product_id: &ProductId) {
		self.stop_attempt(product_id, Registry::end);
	}

	fn worker_crashing(&self, product_id: &ProductId, crashes: u32) {
		let Some(_host) = self.host.upgrade() else { return };
		let Some(callbacks) = self.session().map(|session| session.callbacks.clone()) else {
			return;
		};
		callbacks.worker_crashing(product_id.clone(), crashes);
	}
}
