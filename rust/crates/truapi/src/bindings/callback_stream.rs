//! Foreign subscriptions whose resources follow the core stream's lifetime.

use core::{
	pin::Pin,
	task::{Context, Poll},
};
use std::sync::Arc;

use futures::{
	channel::mpsc,
	stream::{self, BoxStream, Stream, StreamExt},
};
use truapi::latest::{GenericError, HostChatListSubscribeItem};

use super::errors::HostRejection;

/// Host resources retained while the core observes a value.
///
/// The core cancels this handle when it drops the corresponding stream.
#[uniffi::export(foreign)]
pub trait HostSubscription: Send + Sync {
	/// Release this observer's resources without affecting other observers.
	///
	/// Cleanup failures are ignored when the core drops its stream.
	fn cancel(&self) -> Result<(), HostRejection>;
}

/// Receives the current bytes and later changes for one subscribed key.
///
/// Reports after the core drops the stream are ignored.
#[derive(uniffi::Object)]
pub struct BytesObserver {
	/// The stream receiving this observer's reports.
	pub sender: mpsc::UnboundedSender<Result<Option<Vec<u8>>, GenericError>>,
}

#[uniffi::export]
impl BytesObserver {
	/// Replace the current value; `None` means the key has no value.
	pub fn on_update(&self, value: Option<Vec<u8>>) {
		let _ = self.sender.unbounded_send(Ok(value));
	}

	/// Report a read failure to the product's stream.
	pub fn on_error(&self, error: HostRejection) {
		let _ = self.sender.unbounded_send(Err(error.into()));
	}
}

/// Receives the current rooms and later replacements for one product.
///
/// Reports after the core drops the stream are ignored.
#[derive(uniffi::Object)]
pub struct ChatRoomsObserver {
	/// The stream receiving this observer's reports.
	pub sender: mpsc::UnboundedSender<Result<HostChatListSubscribeItem, GenericError>>,
}

#[uniffi::export]
impl ChatRoomsObserver {
	/// Replace the product's room list with `item`.
	pub fn on_update(&self, item: HostChatListSubscribeItem) {
		let _ = self.sender.unbounded_send(Ok(item));
	}

	/// Report a read failure to the product's stream.
	pub fn on_error(&self, error: HostRejection) {
		let _ = self.sender.unbounded_send(Err(error.into()));
	}
}

/// Open a foreign stream, or leave observation to the host event bus.
///
/// Setup failures are stream errors, never a request to use the fallback.
pub fn subscribe<Value: Send + 'static>(
	register: impl FnOnce(
		mpsc::UnboundedSender<Result<Value, GenericError>>,
	) -> Result<Option<Arc<dyn HostSubscription>>, HostRejection>,
) -> Option<BoxStream<'static, Result<Value, GenericError>>> {
	let (sender, receiver) = mpsc::unbounded();
	match register(sender) {
		Ok(Some(subscription)) => Some(CallbackStream::new(receiver, subscription).boxed()),
		Ok(None) => None,
		Err(error) => Some(stream::once(async { Err(error.into()) }).boxed()),
	}
}

/// A core stream that owns the corresponding foreign subscription.
pub struct CallbackStream<Value> {
	receiver: mpsc::UnboundedReceiver<Result<Value, GenericError>>,
	subscription: Arc<dyn HostSubscription>,
}

impl<Value> CallbackStream<Value> {
	/// Retain the host's subscription until the receiver is dropped.
	pub fn new(
		receiver: mpsc::UnboundedReceiver<Result<Value, GenericError>>,
		subscription: Arc<dyn HostSubscription>,
	) -> Self {
		Self { receiver, subscription }
	}
}

impl<Value> Stream for CallbackStream<Value> {
	type Item = Result<Value, GenericError>;

	fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
		self.receiver.poll_next_unpin(context)
	}
}

impl<Value> Drop for CallbackStream<Value> {
	fn drop(&mut self) {
		let _ = self.subscription.cancel();
	}
}
