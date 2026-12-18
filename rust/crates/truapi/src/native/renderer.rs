//! Native observation of renderer trees.

use std::sync::Arc;

use futures::StreamExt;
use truapi::{CallError, Subscription, latest::ProductRendererRenderItem};

use super::subscription::NativeSubscription;
use crate::{Spawner, interrupt::interrupt_reason};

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
