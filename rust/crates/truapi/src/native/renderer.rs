//! Native observation of core streams: renderer trees, and the subscription
//! handle every native observation is cancelled through.

use std::sync::{Arc, Mutex};

use futures::StreamExt;
use truapi::{CallError, Subscription, latest::ProductRendererRenderItem};

use crate::{BackgroundTask, Spawner, interrupt::interrupt_reason};

/// Observer implemented by a native host to receive renderer tree replacements.
#[uniffi::export(foreign)]
pub trait NativeRendererObserver: Send + Sync {
	/// Deliver a complete replacement tree.
	fn on_update(&self, node: ProductRendererRenderItem);

	/// Report that the renderer stream ended without drawing further trees.
	/// The last tree delivered stands.
	fn on_complete(&self);

	/// Report that the product could not serve this render. The last tree
	/// delivered, if any, is partial and must not be treated as final.
	fn on_error(&self, reason: String);
}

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

pub fn observe_renderer(
	mut stream: Subscription<ProductRendererRenderItem, CallError<truapi::latest::GenericError>>,
	observer: Arc<dyn NativeRendererObserver>,
	spawner: Spawner,
) -> Arc<NativeSubscription> {
	spawner.spawn_observation(async move {
		while let Some(item) = stream.next().await {
			match item {
				Ok(node) => observer.on_update(node),
				Err(error) => return observer.on_error(interrupt_reason(error)),
			}
		}
		observer.on_complete();
	})
}
