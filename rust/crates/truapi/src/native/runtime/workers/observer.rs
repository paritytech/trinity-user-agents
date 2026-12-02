//! What following a product's worker reports.

use std::sync::Arc;

use crate::{
	HostRuntime, SigningHost, Spawner, WorkerState,
	native::runtime::{
		NativeSubscription, NativeTrUApiHostRuntime, NativeWorkerExecution, WorkerView,
	},
	platform::ProductId,
	runtime::worker_manager::{WorkerObserver, observe_with},
};

/// Availability of the product's session-owned worker.
#[derive(Clone, uniffi::Enum)]
pub enum NativeWorkerExecutionState {
	/// The session has no demand for the product.
	Idle,
	/// The worker is starting, reloading, reconnecting, or waiting for its next start after a
	/// failure.
	Pending,
	/// The module started and a live connection can accept host calls.
	Running {
		/// Consumer operations on this execution.
		execution: Arc<dyn NativeWorkerExecution>,
	},
}

/// Observes one product without claiming its worker.
#[uniffi::export(rust, foreign)]
pub trait NativeWorkerExecutionObserver: Send + Sync {
	/// Receive the current state at registration, followed by each change in order.
	///
	/// `Running` arrives again when the worker's connection is replaced.
	fn changed(&self, state: NativeWorkerExecutionState);

	/// Finish the observation after the session has delivered its last update.
	fn finished(&self);
}

struct NativeObserver {
	observer: Arc<dyn NativeWorkerExecutionObserver>,
	runtime: Arc<HostRuntime<SigningHost>>,
	spawner: Spawner,
}

impl WorkerObserver for NativeObserver {
	fn changed(&self, state: WorkerState) {
		self.observer.changed(match state {
			WorkerState::Idle => NativeWorkerExecutionState::Idle,
			WorkerState::Pending => NativeWorkerExecutionState::Pending,
			WorkerState::Running(execution) => NativeWorkerExecutionState::Running {
				execution: Arc::new(WorkerView {
					execution,
					runtime: self.runtime.clone(),
					spawner: self.spawner.clone(),
				}),
			},
		});
	}

	fn finished(&self) {
		self.observer.finished();
	}
}

#[uniffi::export]
impl NativeTrUApiHostRuntime {
	/// Follow one worker independently of the consumers that keep it running.
	///
	/// The first update describes the current attempt. Cancellation or session shutdown ends
	/// delivery.
	pub fn observe_worker_execution(
		&self,
		product_id: ProductId,
		observer: Arc<dyn NativeWorkerExecutionObserver>,
	) -> Arc<NativeSubscription> {
		let observer = NativeObserver {
			observer,
			runtime: self.runtime.clone(),
			spawner: self.spawner.clone(),
		};
		Arc::new(observe_with(self.workers(), &product_id, observer).into())
	}
}
