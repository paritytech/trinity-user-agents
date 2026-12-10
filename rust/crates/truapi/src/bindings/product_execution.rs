use std::sync::{
	Arc,
	atomic::{AtomicBool, Ordering},
};

use truapi::latest;

use crate::{
	ChannelId, DebugEvent, DebugSink, FrameSink, HostRuntime, ProductRuntime, ProductRuntimeError,
	Spawner,
	platform::{PermissionAuthorizationRequest, PermissionAuthorizationStatus, ProductContext},
	runtime::HostRole,
};

use super::{
	HostRejection, NativeRendererObserver, NativeRuntimeConfigError, NativeSubscription,
	ProductExecutionConfig, renderer::observe_renderer,
};

/// The transport and cleanup owned by one product execution's host.
///
/// Frames remain encoded protocol messages; host API values use their canonical types.
#[uniffi::export(foreign)]
pub trait ProductCallbacks: Send + Sync {
	/// Send one encoded protocol frame to the product.
	fn emit_frame(&self, frame: Vec<u8>);

	/// Release the host's transport after the core stops accepting frames.
	fn dispose(&self) -> Result<(), HostRejection>;
}

/// A host's observer of untouched protocol frames.
///
/// Observations must return promptly and must not affect product dispatch.
#[uniffi::export(foreign)]
pub trait ProductDebugObserver: Send + Sync {
	/// Receive a frame with its channel and direction from the product's viewpoint.
	fn frame(&self, channel_id: String, direction: String, bytes: Vec<u8>);
}

struct CallbackFrameSink(Arc<dyn ProductCallbacks>);

impl FrameSink for CallbackFrameSink {
	fn emit_frame(&self, frame: Vec<u8>) {
		self.0.emit_frame(frame);
	}
}

struct CallbackDebugSink(Arc<dyn ProductDebugObserver>);

impl DebugSink for CallbackDebugSink {
	fn emit(&self, event: DebugEvent) {
		let DebugEvent::Frame { channel_id, dir, bytes } = event;
		self.0.frame(channel_id.0, dir.wire_str().to_owned(), bytes);
	}
}

/// One product's protocol connection and host controls.
///
/// Disposal stops incoming work and subscriptions before closing the host transport.
#[derive(uniffi::Object)]
pub struct ProductExecution {
	core: ProductRuntime,
	callbacks: Arc<dyn ProductCallbacks>,
	spawner: Spawner,
	disposed: AtomicBool,
}

impl ProductExecution {
	/// Open a validated product connection with host-owned frame transport.
	///
	/// Rejects identities that the host stack does not serve.
	pub fn new<Role: HostRole>(
		runtime: &HostRuntime<Role>,
		product: ProductExecutionConfig,
		callbacks: Arc<dyn ProductCallbacks>,
		debug: Option<Arc<dyn ProductDebugObserver>>,
		spawner: Spawner,
	) -> Result<Arc<Self>, NativeRuntimeConfigError> {
		let product =
			ProductContext::served_by(runtime.stack(), product.product_id, product.execution_kind)?;
		let channel_id = ChannelId(product.product_id.to_string());
		let core = runtime.product_runtime(product, Arc::new(CallbackFrameSink(callbacks.clone())));
		if let Some(observer) = debug {
			core.set_debug_sink(channel_id, Arc::new(CallbackDebugSink(observer)));
		}
		Ok(Arc::new(Self { core, callbacks, spawner, disposed: AtomicBool::new(false) }))
	}
}

#[uniffi::export]
impl ProductExecution {
	/// Dispatch one encoded product frame, returning a typed transport failure.
	pub async fn receive_frame(&self, frame: Vec<u8>) -> Result<(), ProductRuntimeError> {
		self.core.receive_frame(frame).await
	}

	/// Read a permission decision without prompting the user.
	pub async fn permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
	) -> Result<PermissionAuthorizationStatus, HostRejection> {
		Ok(self.core.permission_authorization_status(request).await?)
	}

	/// Read permission decisions in the order requested without prompting.
	pub async fn permission_authorization_statuses(
		&self,
		requests: Vec<PermissionAuthorizationRequest>,
	) -> Result<Vec<PermissionAuthorizationStatus>, HostRejection> {
		Ok(self.core.permission_authorization_statuses(requests).await?)
	}

	/// Store a decision, or clear it with `NotDetermined`.
	pub async fn set_permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
		status: PermissionAuthorizationStatus,
	) -> Result<(), HostRejection> {
		Ok(self.core.set_permission_authorization_status(request, status).await?)
	}

	/// Stop this connection and release its host transport once.
	///
	/// A host cleanup failure is returned after the core has stopped accepting work.
	pub fn dispose(&self) -> Result<(), HostRejection> {
		if self.disposed.swap(true, Ordering::AcqRel) {
			return Ok(());
		}
		self.core.dispose();
		self.callbacks.dispose()
	}

	/// Disconnect the shared authority session and clear its persisted state.
	pub async fn disconnect_session(&self) {
		self.core.disconnect_session().await;
	}

	/// Observe replacement renderer trees until completion or cancellation.
	pub fn render(
		&self,
		request: latest::ProductRendererRenderRequest,
		observer: Arc<dyn NativeRendererObserver>,
	) -> Result<Arc<NativeSubscription>, ProductRuntimeError> {
		Ok(observe_renderer(self.core.control().render(request)?, observer, self.spawner.clone()))
	}

	/// Deliver a host-authored Chat action to this product.
	pub fn publish_chat_action(
		&self,
		action: latest::HostChatActionSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.core.control().publish_chat_action(action)
	}

	/// Deliver an action triggered in a product-rendered body.
	pub fn publish_renderer_action(
		&self,
		item: latest::HostRendererActionSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.core.control().publish_renderer_action(item)
	}
}

impl Drop for ProductExecution {
	fn drop(&mut self) {
		let _ = self.dispose();
	}
}
