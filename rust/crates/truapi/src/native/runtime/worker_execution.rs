//! Native subscriptions to worker state, redraws and material changes.

use std::sync::Arc;

use super::{
	HostRuntime, NativeMaterialsObserver, NativeMaterialsResolution, NativeSubscription,
	NativeTrUApiHostRuntime, ProductId, SigningHost, Spawner, resolve_materials,
};
use crate::{ProductRuntimeError, RendererObserver, WorkerExecution, WorkerObserver};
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
		self.check_worker_host(&execution)?;
		Ok(resolve_materials_for_observer(
			&execution,
			&self.runtime,
			&self.spawner,
			tree,
			context,
			float_filterable,
			observer,
		))
	}
}

impl NativeTrUApiHostRuntime {
	fn check_worker_host(&self, execution: &WorkerExecution) -> Result<(), ProductRuntimeError> {
		if execution.issued_by(self.workers()) { Ok(()) } else { Err(ProductRuntimeError::Denied) }
	}
}

#[uniffi::export]
impl WorkerExecution {
	/// Stream this worker's redraws to `observer` until the subscription is cancelled.
	///
	/// Delivery runs on the issuing host. Returns `Closed` once that host has shut down or the
	/// worker's attempt is retired, and `NotConnected` while no connection is live.
	#[uniffi::method(name = "render")]
	pub fn render_for_observer(
		&self,
		request: latest::ProductRendererRenderRequest,
		observer: Arc<dyn RendererObserver>,
	) -> Result<Arc<NativeSubscription>, ProductRuntimeError> {
		Ok(Arc::new(self.render_to(request, observer)?.into()))
	}
}

/// Resolve a drawn tree with the issuing host's material services.
///
/// Only the execution that produced the tree can receive its fallbacks.
pub fn resolve_materials_for_observer(
	execution: &Arc<WorkerExecution>,
	runtime: &HostRuntime<SigningHost>,
	spawner: &Spawner,
	tree: latest::RendererNode,
	context: latest::RenderContext,
	float_filterable: bool,
	observer: Box<dyn NativeMaterialsObserver>,
) -> Arc<NativeMaterialsResolution> {
	let execution = Arc::downgrade(execution);
	resolve_materials(
		runtime,
		tree,
		context,
		float_filterable,
		observer.into(),
		move |failure| {
			if let Some(execution) = execution.upgrade() {
				let _ = execution.publish_renderer_failure(failure);
			}
		},
		spawner,
	)
}
