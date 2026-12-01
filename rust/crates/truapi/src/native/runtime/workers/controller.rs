//! Carries the worker ledger's starts and stops to the session's worker engine.

use std::sync::Arc;

use super::{
	attempt::StartedAttempt,
	registry::{Registry, Removed},
	worker_manager::WorkerManager,
};
use crate::{host_logic::worker::WorkerController, platform::ProductId};

impl WorkerManager {
	fn stop_attempt(
		&self,
		product_id: &ProductId,
		remove: fn(&mut Registry, &ProductId) -> Option<Removed>,
	) {
		let Some(_runtime) = self.runtime() else { return };
		let removed =
			self.session().and_then(|mut session| remove(&mut session.registry, product_id));
		if let Some(removed) = removed {
			removed.stop();
		}
	}
}

impl WorkerController for WorkerManager {
	fn start_worker(&self, product_id: &ProductId, id: u64) {
		let Some(runtime) = self.runtime() else { return };
		let (previous, started) = {
			let Some(mut session) = self.current(runtime.runtime.worker_ledger(), product_id, id)
			else {
				return;
			};
			let started = Arc::new(StartedAttempt::new(
				session.worker_engine.clone(),
				product_id.clone(),
				id,
				Arc::downgrade(&runtime),
			));
			let timeout = started.deadline(&runtime, session.startup_deadline);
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
		let Some(_runtime) = self.runtime() else { return };
		let Some(callbacks) = self.session().map(|session| session.callbacks.clone()) else {
			return;
		};
		callbacks.worker_crashing(product_id.clone(), crashes);
	}
}
