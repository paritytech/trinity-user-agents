//! Host-owned Pocket cards, observed through a cancellable foreign subscription.

use std::sync::Arc;

use futures::{
	channel::mpsc,
	stream::{self, BoxStream, StreamExt},
};
use truapi::latest::{
	GenericError, HostPocketListSubscribeItem, HostPocketRemoveCardError,
	HostPocketRemoveCardRequest,
};

use super::{
	callback_stream::{CallbackStream, HostSubscription},
	config::ProductExecutionConfig,
	errors::HostRejection,
};
use crate::platform::{PocketPlatform, ProductContext};

/// A host's Pocket collection for products whose cards it owns.
///
/// Subscriptions report a complete initial value and later replacements.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait PocketCallbacks: Send + Sync {
	/// Observe the calling product's cards until the returned subscription is cancelled.
	///
	/// A failed setup returns an error; later failures go to the observer.
	fn subscribe_pocket_cards(
		&self,
		product: ProductExecutionConfig,
		observer: Arc<PocketCardsObserver>,
	) -> Result<Arc<dyn HostSubscription>, HostRejection>;

	/// Remove one of the calling product's cards.
	///
	/// An absent card succeeds; a privileged card fails with `Privileged`.
	async fn remove_pocket_card(
		&self,
		product: ProductExecutionConfig,
		request: HostPocketRemoveCardRequest,
	) -> Result<(), HostPocketRemoveCardError>;
}

/// Receives the Pocket replacements and failures a host reports.
///
/// Reports made after the product drops its subscription are ignored.
#[derive(uniffi::Object)]
pub struct PocketCardsObserver {
	sender: mpsc::UnboundedSender<Result<HostPocketListSubscribeItem, GenericError>>,
}

#[uniffi::export]
impl PocketCardsObserver {
	/// Replace the product's current cards with `item`.
	///
	/// Reports preserve the order in which the host sends them.
	pub fn on_update(&self, item: HostPocketListSubscribeItem) {
		let _ = self.sender.unbounded_send(Ok(item));
	}

	/// Report that the host could not read the product's cards.
	///
	/// The error reaches the product's existing stream.
	pub fn on_error(&self, error: HostRejection) {
		let _ = self.sender.unbounded_send(Err(error.into()));
	}
}

/// Serves the core's Pocket capability through host callbacks.
///
/// Native hosts with a core-owned database can keep their existing collection.
pub struct PocketCallbackPlatform {
	/// The host collection used by every product on this platform.
	pub pocket: Arc<dyn PocketCallbacks>,
}

#[async_trait::async_trait]
impl PocketPlatform for PocketCallbackPlatform {
	fn subscribe_pocket_cards(
		&self,
		product: &ProductContext,
	) -> BoxStream<'static, Result<HostPocketListSubscribeItem, GenericError>> {
		let (sender, receiver) = mpsc::unbounded();
		let observer = Arc::new(PocketCardsObserver { sender });
		match self.pocket.subscribe_pocket_cards(product.into(), observer) {
			Ok(subscription) => CallbackStream::new(receiver, subscription).boxed(),
			Err(error) => stream::once(async { Err(error.into()) }).boxed(),
		}
	}

	async fn remove_pocket_card(
		&self,
		product: &ProductContext,
		request: HostPocketRemoveCardRequest,
	) -> Result<(), HostPocketRemoveCardError> {
		self.pocket.remove_pocket_card(product.into(), request).await
	}
}
