//! What a runtime asks of the engine that runs its workers.

use std::sync::{Arc, Weak};

use crate::{WorkerAttempt, native::runtime::NativeTrUApiHostRuntime, platform::ProductId};

/// Native host callbacks for starting and disposing the worker engine's attempts.
///
/// Calls arrive on whichever thread changed worker demand or reported a failure, which can be the
/// thread constructing the runtime or one of the core's own. Return without blocking: the starts
/// and stops of every product wait behind the call. The core holds no lock meanwhile, so an
/// implementation may call back into the runtime or the attempt.
#[uniffi::export(foreign)]
pub trait WorkerEngine: Send + Sync {
	/// Begin booting the product, reporting module start or failure through this attempt.
	///
	/// The core fails an attempt that is not running 90 seconds after its start, or after it
	/// lost its connection.
	fn start(
		&self,
		product_id: ProductId,
		attempt: Arc<WorkerAttempt>,
		host: Arc<NativeTrUApiHostRuntime>,
	);

	/// Dispose only the specified attempt, even when startup is incomplete.
	///
	/// Arrives once for each started attempt, after its [`Self::start`] call has returned,
	/// including after a failure the attempt reported. It can follow the start of the product's
	/// next attempt.
	fn stop(&self, product_id: ProductId, attempt_id: u64);
}

/// Delivers the shared manager's attempts to the native host.
pub struct EngineBinding {
	host: Weak<NativeTrUApiHostRuntime>,
	engine: Arc<dyn WorkerEngine>,
}

impl EngineBinding {
	/// Install the callbacks after the native host can service a reentrant start.
	pub fn install(host: &Arc<NativeTrUApiHostRuntime>, engine: Arc<dyn WorkerEngine>) {
		let binding = Self { host: Arc::downgrade(host), engine };
		assert!(
			host.workers().install_engine(Arc::new(binding)),
			"a native host has one worker engine"
		);
	}
}

impl crate::WorkerEngine for EngineBinding {
	fn start(&self, product: &ProductId, attempt: Arc<crate::WorkerAttempt>) {
		if let Some(host) = self.host.upgrade() {
			self.engine.start(product.clone(), attempt, host);
		}
	}

	fn stop(&self, product: &ProductId, id: u64) {
		self.engine.stop(product.clone(), id);
	}
}
