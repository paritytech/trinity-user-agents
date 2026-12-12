//! The subscription handle every native observation of a core stream is cancelled through.

use std::sync::{Arc, Mutex};

use crate::{BackgroundTask, Spawner};

/// Cancellable native observation of one core stream.
#[derive(uniffi::Object)]
pub struct NativeSubscription {
	task: Mutex<Option<BackgroundTask>>,
}

#[uniffi::export]
impl NativeSubscription {
	/// Stop delivering updates to the native observer.
	pub fn cancel(&self) {
		let task = self.task.lock().expect("native subscription mutex poisoned").take();
		drop(task);
	}
}

impl From<BackgroundTask> for NativeSubscription {
	fn from(task: BackgroundTask) -> Self {
		Self { task: Mutex::new(Some(task)) }
	}
}

impl Spawner {
	/// Runs `observation` until it ends or the returned subscription is cancelled.
	///
	/// Cancelling or dropping the subscription aborts this future without stopping other tasks.
	pub fn spawn_observation(
		&self,
		observation: impl Future<Output = ()> + Send + 'static,
	) -> Arc<NativeSubscription> {
		Arc::new(self.create_task(observation).into())
	}
}
