//! A worker reference held by a core operation or a native modality until it releases it.

use std::sync::{Arc, Weak};

use super::WorkerManager;

use crate::{ProductId, runtime::RuntimeServices, stack::UnservedProduct};

/// One reference held on a product's worker. Acquiring and dropping it may call
/// into the host, so neither operation should run under a lock.
pub struct WorkerHold {
	manager: Weak<WorkerManager>,
	product: ProductId,
}

impl WorkerHold {
	/// Acquire one reference on the product's worker.
	///
	/// Fails for a product the stack does not serve, without asking the host
	/// to start its worker: that worker can never open.
	pub fn acquire(
		services: &Arc<RuntimeServices>,
		product: &ProductId,
	) -> Result<Self, UnservedProduct> {
		services.stack().require_served(product)?;
		let manager = services.workers();
		manager.acquire(product);
		Ok(Self { manager: Arc::downgrade(manager), product: product.clone() })
	}

	/// The product whose worker this holds.
	pub fn product(&self) -> &ProductId {
		&self.product
	}
}

impl Drop for WorkerHold {
	fn drop(&mut self) {
		// A manager that is gone took its counts with it.
		if let Some(manager) = self.manager.upgrade() {
			manager.release(&self.product);
		}
	}
}
