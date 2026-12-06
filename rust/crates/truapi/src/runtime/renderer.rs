//! Connection-scoped Renderer policy shared by product and native entrypoints.

use std::sync::Arc;

use futures::StreamExt;
use truapi::{
	CallError, Subscription,
	latest::{GenericError, RendererNode},
};

use crate::{host_core::ProductRuntimeError, interrupt::interrupt_reason};

/// Only a Worker execution draws bodies or receives their actions. No session
/// and no native adapter are required, so a signed-out host still renders.
pub fn renderer_access_for(
	execution_kind: crate::platform::ExecutableKind,
) -> Result<(), ProductRuntimeError> {
	if execution_kind != crate::platform::ExecutableKind::Worker {
		return Err(ProductRuntimeError::Denied);
	}
	Ok(())
}

/// Receives the trees a worker draws for one render, then at most one terminal call.
///
/// No terminal call follows a cancelled render or a host that shut down.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export(foreign))]
pub trait RendererObserver: Send + Sync {
	/// Deliver a complete replacement tree.
	fn on_update(&self, node: RendererNode);

	/// Report that the renderer stream ended without drawing further trees.
	/// The last tree delivered stands.
	fn on_complete(&self);

	/// Report that the product could not serve this render. The last tree
	/// delivered, if any, is partial and must not be treated as final.
	fn on_error(&self, reason: String);
}

/// Deliver complete redraws until the renderer finishes or reports its first error.
///
/// A stream error reaches `on_error` once and ends delivery.
pub async fn deliver_render(
	mut stream: Subscription<RendererNode, CallError<GenericError>>,
	observer: Arc<dyn RendererObserver>,
) {
	while let Some(item) = stream.next().await {
		match item {
			Ok(node) => observer.on_update(node),
			Err(error) => return observer.on_error(interrupt_reason(error)),
		}
	}
	observer.on_complete();
}
