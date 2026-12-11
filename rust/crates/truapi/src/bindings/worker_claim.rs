//! Host-owned demand for a product worker.

use std::sync::{Arc, Mutex};

use crate::WorkerHold;

/// One consumer's reference on a product worker.
///
/// Release the claim when its owner finishes. Dropping the last handle also releases it.
#[derive(uniffi::Object)]
pub struct NativeWorkerClaim {
	reference: Mutex<Option<WorkerHold>>,
}

impl NativeWorkerClaim {
	/// Own a worker reference, or an inert claim for an unserved native product.
	///
	/// The reference remains held until this claim is released or dropped.
	#[must_use]
	pub fn new(reference: Option<WorkerHold>) -> Arc<Self> {
		Arc::new(Self { reference: Mutex::new(reference) })
	}
}

#[uniffi::export]
impl NativeWorkerClaim {
	/// Release this claim once, even if several owners of this handle call concurrently.
	pub fn release(&self) {
		let reference = self.reference.lock().expect("worker claim mutex poisoned").take();
		drop(reference);
	}
}
