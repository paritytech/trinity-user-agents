//! A worker reference held by a core operation or a native modality until it releases it.

use std::sync::{Arc, Mutex, Weak};

use truapi::CancellationToken;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::wasm_bindgen;

use super::{WorkerManager, WorkerObserver, WorkerState};

use crate::{BackgroundTask, ProductId, runtime::RuntimeServices, stack::UnservedProduct};

/// Why a product's worker cannot be held.
#[derive(Debug, PartialEq, thiserror::Error)]
#[must_use]
pub enum WorkerHoldError {
	/// The stack serves no product under this id, so its worker can never open.
	#[error(transparent)]
	Unserved(#[from] UnservedProduct),
	/// The host session ended and shut its workers down.
	#[error("the session's workers are shut down")]
	ShutDown,
}

/// One reference held on a product's worker. Acquiring and dropping it may call
/// into the host, so neither operation should run under a lock.
#[must_use = "the worker stays claimed until the hold is dropped"]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Object))]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct WorkerHold {
	manager: Weak<WorkerManager>,
	release: Mutex<Option<CancellationToken>>,
	product: ProductId,
}

impl WorkerHold {
	/// Acquire one reference on the product's worker.
	///
	/// Fails for a product the stack does not serve and after the session's
	/// workers shut down, without asking the host to start a worker.
	pub fn acquire(
		services: &Arc<RuntimeServices>,
		product: &ProductId,
	) -> Result<Self, WorkerHoldError> {
		services.stack().require_served(product)?;
		let manager = services.workers();
		let hold = Self {
			manager: Arc::downgrade(manager),
			release: Mutex::new(Some(CancellationToken::default())),
			product: product.clone(),
		};
		if manager.acquire(product) { Ok(hold) } else { Err(WorkerHoldError::ShutDown) }
	}

	/// Deliver the first ready execution and finish, or finish without one on release or shutdown.
	///
	/// Returns `None` if the claim is already released or its manager is gone.
	pub fn wait_with(&self, observer: Arc<dyn WorkerObserver>) -> Option<BackgroundTask> {
		use futures::StreamExt;

		let manager = self.manager.upgrade()?;
		let release = self.release.lock().expect("worker hold mutex poisoned").clone()?;
		let mut states = manager.observe(&self.product).take_until(release.cancelled());
		let workers = self.manager.clone();
		Some(manager.spawner.create_task(async move {
			while let Some(state) = states.next().await {
				let WorkerState::Running { execution } = &state else { continue };
				let Some(manager) = workers.upgrade() else { break };
				if manager.state(execution.product()) == state && !release.is_cancelled() {
					observer.changed(state);
					break;
				}
			}
			observer.finished();
		}))
	}

	/// The product whose worker this holds.
	pub fn product(&self) -> &ProductId {
		&self.product
	}
}

#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl WorkerHold {
	/// Release this reference once. Other consumers keep their claims.
	pub fn release(&self) {
		let release = self.release.lock().expect("worker hold mutex poisoned").take();
		let Some(release) = release else { return };
		release.cancel();
		if let Some(manager) = self.manager.upgrade() {
			manager.release(&self.product);
		}
	}
}

impl Drop for WorkerHold {
	fn drop(&mut self) {
		self.release();
	}
}
