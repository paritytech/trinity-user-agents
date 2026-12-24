//! Platform executor for background tasks.

use core::future::Future;
#[cfg(any(test, not(target_arch = "wasm32")))]
use std::sync::Arc;
#[cfg(all(test, not(target_arch = "wasm32")))]
use std::sync::atomic::Ordering;

#[cfg(any(test, not(target_arch = "wasm32")))]
use futures::future::BoxFuture;
use futures::{
	FutureExt,
	future::{AbortHandle, Abortable},
};

/// Background executor bound to a native Tokio runtime or the local WASM executor.
/// Native hosts retain ownership of their runtime; tasks submitted after its
/// shutdown are cancelled.
#[derive(Clone)]
pub struct Spawner(Executor);

#[derive(Clone)]
enum Executor {
	#[cfg(not(target_arch = "wasm32"))]
	Tokio(tokio::runtime::Handle),
	#[cfg(target_arch = "wasm32")]
	Wasm,
	#[cfg(any(test, not(target_arch = "wasm32")))]
	Custom(Arc<dyn Fn(BoxFuture<'static, ()>) + Send + Sync>),
}

#[cfg(target_arch = "wasm32")]
impl Default for Spawner {
	fn default() -> Self {
		Self(Executor::Wasm)
	}
}

impl Spawner {
	/// Bind tasks to the host's runtime, including calls from outside that runtime.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn new(handle: tokio::runtime::Handle) -> Self {
		Self(Executor::Tokio(handle))
	}

	/// Route tasks through a native host's execution scope and cancellation group.
	#[cfg(any(test, not(target_arch = "wasm32")))]
	pub fn with_scheduler(spawn: impl Fn(BoxFuture<'static, ()>) + Send + Sync + 'static) -> Self {
		Self(Executor::Custom(Arc::new(spawn)))
	}

	/// Schedule background work on this executor.
	pub fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
		match &self.0 {
			#[cfg(not(target_arch = "wasm32"))]
			Executor::Tokio(handle) => {
				handle.spawn(task);
			},
			#[cfg(target_arch = "wasm32")]
			Executor::Wasm => wasm_bindgen_futures::spawn_local(task),
			#[cfg(any(test, not(target_arch = "wasm32")))]
			Executor::Custom(spawn) => spawn(Box::pin(task)),
		}
	}

	/// Schedule `task` on this executor for as long as the returned handle lives.
	///
	/// Dropping the handle stops the task at its next await point.
	#[must_use = "dropping the handle stops the task"]
	pub fn create_task(&self, task: impl Future<Output = ()> + Send + 'static) -> BackgroundTask {
		let (abort, registration) = AbortHandle::new_pair();
		let abortable = Abortable::new(task, registration).map(|_| ());
		self.spawn(abortable);
		BackgroundTask(abort)
	}
}

/// A task running on a [`Spawner`] until this handle is dropped.
pub struct BackgroundTask(AbortHandle);

impl Drop for BackgroundTask {
	fn drop(&mut self) {
		self.0.abort();
	}
}

#[cfg(test)]
impl Spawner {
	/// Control scheduling in tests that need to queue, gate, or observe tasks.
	pub fn with_test_scheduler(
		spawn: impl Fn(BoxFuture<'static, ()>) + Send + Sync + 'static,
	) -> Self {
		Self::with_scheduler(spawn)
	}

	/// Keep blocking fixtures from stalling other tasks on native targets.
	pub fn for_test() -> Self {
		#[cfg(not(target_arch = "wasm32"))]
		{
			Self::counting().0
		}
		#[cfg(target_arch = "wasm32")]
		{
			Self::with_test_scheduler(futures::executor::block_on)
		}
	}

	/// Track completed tasks while allowing each to run independently.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn counting() -> (Self, Arc<std::sync::atomic::AtomicUsize>) {
		let finished = Arc::new(std::sync::atomic::AtomicUsize::new(0));
		let counter = finished.clone();
		let spawner = Self::with_test_scheduler(move |task| {
			let counter = counter.clone();
			std::thread::spawn(move || {
				futures::executor::block_on(task);
				counter.fetch_add(1, Ordering::SeqCst);
			});
		});
		(spawner, finished)
	}
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
