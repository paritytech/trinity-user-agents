//! Native subscriptions to worker state, redraws and material changes.

use std::sync::Arc;

use super::{
	HostRuntime, NativeMaterialsObserver, NativeMaterialsResolution, NativeRendererObserver,
	NativeSubscription, NativeTrUApiHostRuntime, ProductId, SigningHost, Spawner, observe_renderer,
	resolve_materials,
};
use crate::{ProductRuntimeError, WorkerExecution, WorkerObserver, runtime::worker_manager};
use truapi::latest;

#[uniffi::export]
impl NativeTrUApiHostRuntime {
	/// Follow a worker's current state and subsequent changes without claiming it.
	pub fn observe_worker_execution(
		&self,
		product_id: ProductId,
		observer: Arc<dyn WorkerObserver>,
	) -> Arc<NativeSubscription> {
		Arc::new(worker_manager::observe_with(self.workers(), &product_id, observer).into())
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
		let issued_here = execution
			.manager()
			.is_some_and(|issuer| std::ptr::eq(Arc::as_ptr(&issuer), self.workers()));
		if issued_here { Ok(()) } else { Err(ProductRuntimeError::Denied) }
	}
}

#[uniffi::export]
impl WorkerExecution {
	/// Stream this worker's redraws to `observer` until the subscription is cancelled.
	///
	/// Delivery runs on the issuing host. Returns `Closed` once that host has shut down.
	#[uniffi::method(name = "render")]
	pub fn render_for_observer(
		&self,
		request: latest::ProductRendererRenderRequest,
		observer: Arc<dyn NativeRendererObserver>,
	) -> Result<Arc<NativeSubscription>, ProductRuntimeError> {
		let manager = self.manager().ok_or(ProductRuntimeError::Closed)?;
		Ok(observe_renderer(self.render(request)?, observer, manager.spawner()))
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
