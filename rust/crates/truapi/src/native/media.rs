//! Trusted native Media bridge: the optional capture/RTC/compositor backend a
//! native host installs per product execution.
//!
//! Callbacks use canonical platform types directly. UniFFI validates bounded
//! byte values before publishing events to the core.

use async_trait::async_trait;
use std::sync::Arc;

use futures::stream::{BoxStream, StreamExt, TryStreamExt};
use truapi::latest::GenericError;

use crate::{
	platform::{
		MediaBackendCapabilities, MediaBackendCommand, MediaBackendEvent, MediaBackendResponse,
		MediaPlatform, ProductContext,
	},
	terminating_queue::{
		MEDIA_BACKEND_EVENT_CAPACITY, MEDIA_EVENT_OVERFLOW, PushError, TerminatingQueue,
	},
};

/// Finite, redacted failures on the trusted native Media bridge.
#[derive(Debug, Clone, Copy, thiserror::Error, uniffi::Error)]
#[must_use]
pub enum NativeMediaError {
	/// The event sink or backend subscription is already closed.
	#[error("media backend closed")]
	Closed,
	/// The bounded event queue overflowed; the stream terminates.
	#[error("{}", MEDIA_EVENT_OVERFLOW)]
	EventOverflow,
	/// Any other backend failure, redacted before it reaches the core.
	#[error("media backend failure")]
	BackendFailure,
}

impl From<uniffi::UnexpectedUniFFICallbackError> for NativeMediaError {
	fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
		Self::BackendFailure
	}
}

impl From<PushError> for NativeMediaError {
	fn from(error: PushError) -> Self {
		match error {
			PushError::Closed => Self::Closed,
			PushError::Overflow => Self::EventOverflow,
		}
	}
}

impl From<NativeMediaError> for GenericError {
	fn from(error: NativeMediaError) -> Self {
		Self { reason: error.to_string() }
	}
}

/// Complete, trusted capture/RTC/compositor adapter. Callbacks must not log
/// descriptions, candidates, device identifiers, or relay credentials.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeMediaCallbacks: Send + Sync {
	/// Probe availability without prompting or capturing.
	async fn capabilities(
		&self,
		product: ProductContext,
	) -> Result<MediaBackendCapabilities, NativeMediaError>;

	/// Start a live stream, publishing the current viewport first. Return
	/// promptly; the sink may be called from any thread, including this call.
	fn subscribe(
		&self,
		product: ProductContext,
		runtime_id: u64,
		event_sink: Arc<NativeMediaEventSink>,
	) -> Result<(), NativeMediaError>;

	/// Capture may await a picker, but cancellation and teardown must remain
	/// independently actionable while another command is pending.
	async fn command(
		&self,
		product: ProductContext,
		runtime_id: u64,
		command: MediaBackendCommand,
	) -> Result<MediaBackendResponse, NativeMediaError>;

	/// Release the event subscription; idempotent, prompt, and nonblocking.
	/// Runtime resources are released separately by CloseRuntime.
	fn unsubscribe(&self, runtime_id: u64);
}

/// Trusted live event publisher scoped to one product runtime. Closing the
/// subscription invalidates every retained copy of this sink.
#[derive(uniffi::Object)]
pub struct NativeMediaEventSink {
	events: Arc<TerminatingQueue<MediaBackendEvent, NativeMediaError>>,
}

#[uniffi::export]
impl NativeMediaEventSink {
	/// Publish one private event. Overflow terminates the stream instead of
	/// silently dropping state; no further event can be accepted.
	pub fn publish(&self, event: MediaBackendEvent) -> Result<(), NativeMediaError> {
		Ok(self.events.push(event)?)
	}
}

pub struct MediaCallbackPlatform {
	pub callbacks: Arc<dyn NativeMediaCallbacks>,
}

#[async_trait]
impl MediaPlatform for MediaCallbackPlatform {
	async fn media_backend_capabilities(
		&self,
		product: &ProductContext,
	) -> Result<MediaBackendCapabilities, GenericError> {
		self.callbacks.capabilities(product.clone()).await.map_err(Into::into)
	}

	fn media_backend_events(
		&self,
		product: &ProductContext,
		runtime_id: u64,
	) -> BoxStream<'static, Result<MediaBackendEvent, GenericError>> {
		let events = Arc::new(TerminatingQueue::new(
			MEDIA_BACKEND_EVENT_CAPACITY,
			NativeMediaError::EventOverflow,
		));
		let sink = Arc::new(NativeMediaEventSink { events: events.clone() });
		let callbacks = self.callbacks.clone();
		let stream = events.read(move || callbacks.unsubscribe(runtime_id));
		if let Err(error) = self.callbacks.subscribe(product.clone(), runtime_id, sink) {
			events.fail(error);
		}
		stream.map_err(GenericError::from).boxed()
	}

	async fn media_backend_command(
		&self,
		product: &ProductContext,
		runtime_id: u64,
		command: MediaBackendCommand,
	) -> Result<MediaBackendResponse, GenericError> {
		self.callbacks
			.command(product.clone(), runtime_id, command)
			.await
			.map_err(Into::into)
	}
}
