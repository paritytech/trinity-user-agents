//! A worker reference held by a core operation or a native modality until it releases it.

use std::sync::{
	Arc, Weak,
	atomic::{AtomicBool, Ordering},
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::wasm_bindgen;

use super::WorkerManager;

use crate::{ProductId, runtime::RuntimeServices, stack::UnservedProduct};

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
	released: AtomicBool,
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
			released: AtomicBool::new(false),
			product: product.clone(),
		};
		if manager.acquire(product) { Ok(hold) } else { Err(WorkerHoldError::ShutDown) }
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
		if !self.released.swap(true, Ordering::Relaxed) &&
			let Some(manager) = self.manager.upgrade()
		{
			manager.release(&self.product);
		}
	}
}

impl Drop for WorkerHold {
	fn drop(&mut self) {
		self.release();
	}
}
