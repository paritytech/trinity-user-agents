//! Native subscriptions to worker state, redraws and material changes.

use std::sync::Arc;

use super::{
	HostRuntime, NativeMaterialsObserver, NativeMaterialsResolution, NativeRendererObserver,
	NativeSubscription, NativeTrUApiHostRuntime, ProductId, SigningHost, Spawner, observe_renderer,
	resolve_materials,
};
use crate::{
	ProductRuntimeError, WorkerExecution, WorkerObserver, runtime::worker_manager::observe_with,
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
		Arc::new(observe_with(self.workers(), &product_id, observer).into())
	}

	/// Stream redraws from this host's observed execution until cancellation.
	pub fn render_worker(
		&self,
		execution: Arc<WorkerExecution>,
		request: latest::ProductRendererRenderRequest,
		observer: Arc<dyn NativeRendererObserver>,
	) -> Result<Arc<NativeSubscription>, ProductRuntimeError> {
		self.check_worker_host(&execution)?;
		execution.render_for_observer(request, observer, &self.spawner)
	}

	/// Resolve a tree's materials and report any fallback to the worker that drew it.
	pub fn resolve_worker_materials(
		&self,
		execution: Arc<WorkerExecution>,
		tree: latest::RendererNode,
		context: latest::RenderContext,
		float_filterable: bool,
		observer: Box<dyn NativeMaterialsObserver>,
	) -> Result<Arc<NativeMaterialsResolution>, ProductRuntimeError> {
		self.check_worker_host(&execution)?;
		Ok(execution.resolve_materials_for_observer(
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
		if execution.belongs_to(self.workers()) { Ok(()) } else { Err(ProductRuntimeError::Denied) }
	}
}

impl WorkerExecution {
	pub(super) fn render_for_observer(
		&self,
		request: latest::ProductRendererRenderRequest,
		observer: Arc<dyn NativeRendererObserver>,
		spawner: &Spawner,
	) -> Result<Arc<NativeSubscription>, ProductRuntimeError> {
		Ok(observe_renderer(self.render(request)?, observer, spawner.clone()))
	}

	pub(super) fn resolve_materials_for_observer(
		self: &Arc<Self>,
		runtime: &HostRuntime<SigningHost>,
		spawner: &Spawner,
		tree: latest::RendererNode,
		context: latest::RenderContext,
		float_filterable: bool,
		observer: Box<dyn NativeMaterialsObserver>,
	) -> Arc<NativeMaterialsResolution> {
		let execution = Arc::downgrade(self);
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
}
