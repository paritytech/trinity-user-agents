//! Native subscriptions to worker state, redraws and material changes.

use std::sync::Arc;

use super::{
	NativeMaterialsObserver, NativeMaterialsResolution, NativeSubscription,
	NativeTrUApiHostRuntime, ProductId, resolve_materials,
};
use crate::{
	ProductRuntimeError, RendererObserver, WorkerExecution, WorkerHold, WorkerObserver, WorkerState,
};
use truapi::latest;

#[uniffi::export]
impl NativeTrUApiHostRuntime {
	/// Follow a worker's current state and subsequent changes without claiming it.
	pub fn observe_worker_execution(
		&self,
		product_id: ProductId,
		observer: Arc<dyn WorkerObserver>,
	) -> Arc<NativeSubscription> {
		Arc::new(self.workers().observe_with(&product_id, observer).into())
	}

	/// Deliver an action from a rendered body to the product's running worker.
	///
	/// The action is buffered until the worker subscribes. Fails with `NotConnected` while
	/// the worker is not running, `Closed` when it is retired during the call, and
	/// `BufferFull` when the worker has not subscribed and the buffer is full.
	pub fn publish_worker_renderer_action(
		&self,
		product_id: ProductId,
		action: latest::HostRendererActionSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		match self.workers().state(&product_id) {
			WorkerState::Running { execution } => execution.publish_renderer_action(action),
			WorkerState::Idle | WorkerState::Pending => Err(ProductRuntimeError::NotConnected),
		}
	}

	/// Resolve a tree's materials and report any fallback to the worker that drew it.
	///
	/// Fails with `Denied` for an execution another host issued: material services belong to
	/// one host.
	pub fn resolve_worker_materials(
		&self,
		execution: Arc<WorkerExecution>,
		tree: latest::RendererNode,
		context: latest::RenderContext,
		float_filterable: bool,
		observer: Box<dyn NativeMaterialsObserver>,
	) -> Result<Arc<NativeMaterialsResolution>, ProductRuntimeError> {
		if !execution.issued_by(self.workers()) {
			return Err(ProductRuntimeError::Denied);
		}
		let execution = Arc::downgrade(&execution);
		Ok(resolve_materials(
			&self.runtime,
			tree,
			context,
			float_filterable,
			observer.into(),
			move |failure| {
				if let Some(execution) = execution.upgrade() {
					let _ = execution.publish_renderer_failure(failure);
				}
			},
			&self.spawner,
		))
	}
}

#[uniffi::export]
impl WorkerHold {
	/// Observe one ready execution while this claim is active.
	///
	/// Release or shutdown ends the wait without a value. Returns `None` if the claim
	/// is already released or the manager is gone.
	pub fn wait_for_execution(
		&self,
		observer: Arc<dyn WorkerObserver>,
	) -> Option<Arc<NativeSubscription>> {
		self.wait_with(observer).map(|task| Arc::new(task.into()))
	}
}

#[uniffi::export]
impl WorkerExecution {
	/// Stream this worker's redraws to `observer` until the subscription is cancelled.
	///
	/// Delivery runs on the issuing host. Returns `Closed` once that host has shut down or the
	/// worker's attempt is retired, and `NotConnected` while no connection is live.
	pub fn render(
		&self,
		request: latest::ProductRendererRenderRequest,
		observer: Arc<dyn RendererObserver>,
	) -> Result<Arc<NativeSubscription>, ProductRuntimeError> {
		Ok(Arc::new(self.render_to(request, observer)?.into()))
	}
}
