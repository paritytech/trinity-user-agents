//! Session-owned product worker startup, cancellation and availability.

mod attempt;
mod engine;
mod observer;
mod platform;
mod registry;
mod session;

pub use attempt::NativeWorkerAttempt;
pub use engine::NativeWorkerEngine;
pub use observer::{NativeWorkerExecutionObserver, NativeWorkerExecutionState};
pub use platform::NativeWorkerPlatform;

use crate::{ProductId, WorkerManager, runtime::worker_manager};
use parking_lot::MappedMutexGuard;
use session::Session;

impl WorkerManager {
	/// Lock the session while this attempt still serves the product's demand.
	fn current(&self, product_id: &ProductId, id: u64) -> Option<MappedMutexGuard<'_, Session>> {
		let session = worker_manager::native_platform(self)?.session()?;
		self.is_current(product_id, id).then_some(session)
	}
}
