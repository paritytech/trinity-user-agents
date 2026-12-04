//! Connection-scoped Renderer policy shared by product and native entrypoints.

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

/// Deliver complete redraws until the renderer finishes or reports its first error.
///
/// A stream error reaches the error callback once and ends delivery.
pub async fn deliver_render(
	mut stream: Subscription<RendererNode, CallError<GenericError>>,
	mut on_update: impl FnMut(RendererNode),
	on_complete: impl FnOnce(),
	on_error: impl FnOnce(String),
) {
	while let Some(item) = stream.next().await {
		match item {
			Ok(node) => on_update(node),
			Err(error) => return on_error(interrupt_reason(error)),
		}
	}
	on_complete();
}
