mod execution_attachment;

#[cfg(not(target_arch = "wasm32"))]
mod native;

use std::sync::{
	Arc, Mutex,
	atomic::{AtomicBool, Ordering},
};

use truapi::{latest, versioned::IntoLatest};

use crate::{
	BackgroundTask, Bytes32, ChannelId, DebugEvent, DebugSink, FrameSink, HostAdmin, HostRuntime,
	ProductId, ProductRuntime, ProductRuntimeError, Spawner,
	host_core::ConnectionAdapters,
	platform::{
		CoreAdmin, PermissionAuthorizationRequest, PermissionAuthorizationStatus, ProductContext,
	},
	runtime::HostRole,
};

use super::{
	HostRejection, NativeRendererObserver, NativeRuntimeConfigError, events::EventBus,
	renderer::observe_renderer,
};

pub use execution_attachment::ProductConnectionFactory;
use execution_attachment::{ExecutionAttachment, ExecutionTransport};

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

struct CallbackTransport(Arc<dyn ProductCallbacks>);

impl FrameSink for CallbackTransport {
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

impl ExecutionTransport for CallbackTransport {
	fn stop(&self) -> Result<(), HostRejection> {
		self.0.dispose()
	}
}

/// Adds host-owned persistence to a renderer observation.
///
/// Hosts without persistence pass no decorator; protocol rendering stays shared.
pub trait RendererObserverDecorator: Send + Sync {
	/// Retain any resources needed to persist this render until its observation ends.
	fn decorate(
		&self,
		product_id: &ProductId,
		context: &latest::RenderContext,
		observer: Arc<dyn NativeRendererObserver>,
	) -> Arc<dyn NativeRendererObserver>;
}

/// Why an execution refused another transport attachment.
///
/// A detached execution can attach again; a disposed execution cannot.
#[must_use]
#[derive(Debug, thiserror::Error)]
enum ExecutionAttachError {
	/// The execution has already ended.
	#[error("product execution is closed")]
	Closed,
	/// The execution already owns a transport registration.
	#[error("product execution already has a transport")]
	AlreadyAttached,
}

/// One product execution's identity, permissions, action channels and connections.
///
/// Connections may reconnect without ending the execution. Disposal ends every connection and
/// releases its transport before clearing execution-owned permissions and channels.
#[derive(uniffi::Object)]
pub struct ProductExecution {
	product: ProductContext,
	adapters: ConnectionAdapters,
	admin: HostAdmin,
	events: Arc<EventBus>,
	shared_events: Arc<EventBus>,
	spawner: Spawner,
	factory: Arc<dyn ProductConnectionFactory>,
	decorator: Option<Arc<dyn RendererObserverDecorator>>,
	attachment: Mutex<Option<Arc<ExecutionAttachment>>>,
	closed: AtomicBool,
}

impl ProductExecution {
	/// Open an execution after validating its identity against the host stack.
	///
	/// The same adapters serve host administration and every attached protocol connection.
	pub fn new<Role: HostRole + Send + Sync + 'static>(
		runtime: Arc<HostRuntime<Role>>,
		product: ProductContext,
		adapters: ConnectionAdapters,
		events: Arc<EventBus>,
		shared_events: Arc<EventBus>,
		spawner: Spawner,
		decorator: Option<Arc<dyn RendererObserverDecorator>>,
	) -> Result<Arc<Self>, NativeRuntimeConfigError> {
		let product =
			ProductContext::served_by(runtime.stack(), product.product_id, product.execution_kind)?;
		let admin = runtime.product_admin_with(product.clone(), adapters.clone());
		let factory_product = product.clone();
		let factory_adapters = adapters.clone();
		let factory = Arc::new(move |sink| {
			Ok(Arc::new(runtime.product_runtime_with(
				factory_product.clone(),
				factory_adapters.clone(),
				sink,
			)))
		});
		Ok(Arc::new(Self {
			product,
			adapters,
			admin,
			events,
			shared_events,
			spawner,
			factory,
			decorator,
			attachment: Mutex::new(None),
			closed: AtomicBool::new(false),
		}))
	}

	/// The immutable identity validated when this execution opened.
	///
	/// Every transport connection and administrative operation uses this context.
	#[must_use]
	pub fn context(&self) -> &ProductContext {
		&self.product
	}

	/// Whether permanent disposal has begun.
	///
	/// Transport disconnection alone does not close an execution.
	pub fn is_closed(&self) -> bool {
		self.closed.load(Ordering::Acquire)
	}

	/// Reserve the execution's single transport attachment.
	///
	/// The reservation also prevents concurrent starts while transport setup is in flight.
	fn begin_attachment(&self) -> Result<Arc<ExecutionAttachment>, ExecutionAttachError> {
		let mut current = self.attachment.lock().expect("product execution mutex poisoned");
		if self.is_closed() {
			return Err(ExecutionAttachError::Closed);
		}
		if current.is_some() {
			return Err(ExecutionAttachError::AlreadyAttached);
		}
		let attachment = Arc::new(ExecutionAttachment::default());
		*current = Some(attachment.clone());
		Ok(attachment)
	}

	/// End a particular attachment without affecting a replacement or the execution.
	///
	/// Used when transport startup fails or a registration stops.
	fn detach(&self, attachment: &Arc<ExecutionAttachment>) -> Result<(), HostRejection> {
		let detached = {
			let mut current = self.attachment.lock().expect("product execution mutex poisoned");
			if current.as_ref().is_some_and(|active| Arc::ptr_eq(active, attachment)) {
				current.take()
			} else {
				None
			}
		};
		match detached {
			Some(attachment) => attachment.stop(),
			None => Ok(()),
		}
	}

	/// Construct and track a connection for the reserved attachment.
	///
	/// A connection racing disposal is stopped before it can escape this call.
	fn attach_connection(
		&self,
		attachment: &Arc<ExecutionAttachment>,
		sink: Arc<dyn FrameSink>,
	) -> Result<Arc<ProductRuntime>, ProductRuntimeError> {
		{
			let current = self.attachment.lock().expect("product execution mutex poisoned");
			self.require_open()?;
			if !current.as_ref().is_some_and(|active| Arc::ptr_eq(active, attachment)) {
				return Err(ProductRuntimeError::Closed);
			}
		}
		let core = self.factory.product_runtime(sink)?;
		attachment.connect(core.clone())?;
		Ok(core)
	}

	/// Attach host callbacks as this execution's frame transport.
	///
	/// The host's cleanup callback runs once after all attached dispatch has stopped.
	pub fn attach_callbacks(
		&self,
		callbacks: Arc<dyn ProductCallbacks>,
		debug: Option<Arc<dyn ProductDebugObserver>>,
	) -> Result<(), ProductRuntimeError> {
		let attachment = self.begin_attachment().map_err(|error| match error {
			ExecutionAttachError::Closed => ProductRuntimeError::Closed,
			ExecutionAttachError::AlreadyAttached => ProductRuntimeError::Unsupported,
		})?;
		let transport = Arc::new(CallbackTransport(callbacks));
		let result = self.attach_connection(&attachment, transport.clone());
		let core = match result {
			Ok(core) => core,
			Err(error) => {
				attachment.set_transport(transport);
				let _ = self.detach(&attachment);
				return Err(error);
			},
		};
		if let Some(observer) = debug {
			core.set_debug_sink(
				ChannelId(self.product.product_id.to_string()),
				Arc::new(CallbackDebugSink(observer)),
			);
		}
		let connected = attachment.set_direct(core);
		let installed = attachment.set_transport(transport);
		if connected && installed {
			Ok(())
		} else {
			let _ = self.detach(&attachment);
			Err(ProductRuntimeError::Closed)
		}
	}

	fn require_open(&self) -> Result<(), ProductRuntimeError> {
		if self.is_closed() { Err(ProductRuntimeError::Closed) } else { Ok(()) }
	}

	fn require_authorization_open(&self) -> Result<(), HostRejection> {
		self.require_open().map_err(|_| HostRejection::Rejected {
			reason: "product execution is closed".to_string(),
		})
	}
}

#[uniffi::export]
impl ProductExecution {
	/// Dispatch one frame through the callback transport.
	///
	/// Late frames after permanent disposal succeed without starting work.
	pub async fn receive_frame(&self, frame: Vec<u8>) -> Result<(), ProductRuntimeError> {
		if self.is_closed() {
			return Ok(());
		}
		let core = self
			.attachment
			.lock()
			.expect("product execution mutex poisoned")
			.as_ref()
			.and_then(|attachment| attachment.direct());
		match core {
			Some(core) => core.receive_frame(frame).await,
			None if self.is_closed() => Ok(()),
			None => Err(ProductRuntimeError::NotConnected),
		}
	}

	/// Read a permission decision without prompting the user.
	pub async fn permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
	) -> Result<PermissionAuthorizationStatus, HostRejection> {
		Ok(self.admin.permission_authorization_status(request).await?)
	}

	/// Read permission decisions in the order requested without prompting.
	pub async fn permission_authorization_statuses(
		&self,
		requests: Vec<PermissionAuthorizationRequest>,
	) -> Result<Vec<PermissionAuthorizationStatus>, HostRejection> {
		Ok(self.admin.permission_authorization_statuses(requests).await?)
	}

	/// Store a decision, or clear it with `NotDetermined`.
	pub async fn set_permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
		status: PermissionAuthorizationStatus,
	) -> Result<(), HostRejection> {
		Ok(self.admin.set_permission_authorization_status(request, status).await?)
	}

	/// Authorize an operation using this execution's saved and one-use permissions.
	pub async fn authorize_remote_permission(
		&self,
		request: latest::RemotePermissionRequest,
	) -> Result<bool, HostRejection> {
		self.require_authorization_open()?;
		let response = self
			.admin
			.product_runtime()
			.authorize_remote_permission(&truapi::CallContext::default(), request.into())
			.await
			.map_err(|error| HostRejection::Rejected { reason: format!("{error:?}") })?;
		self.require_authorization_open()?;
		Ok(response.into_latest().granted)
	}

	/// Authorize a capability gated by the host's product container.
	pub async fn authorize_device_permission(
		&self,
		request: latest::HostDevicePermissionRequest,
	) -> Result<bool, HostRejection> {
		self.require_authorization_open()?;
		let response = self
			.admin
			.product_runtime()
			.authorize_device_permission(&truapi::CallContext::default(), request.into())
			.await
			.map_err(|error| HostRejection::Rejected { reason: format!("{error:?}") })?;
		self.require_authorization_open()?;
		Ok(response.into_latest().granted)
	}

	/// Read the active session's chat secret, absent without an active session.
	pub async fn session_chat_identity_key(&self) -> Result<Option<Bytes32>, HostRejection> {
		Ok(self.admin.get_session_chat_identity_key().await?)
	}

	/// Resolve a product subtree key, bounding remote requests by `timeout_ms`.
	pub async fn product_subtree_public_key(
		&self,
		product_id: ProductId,
		timeout_ms: Option<u32>,
	) -> Result<Option<Bytes32>, HostRejection> {
		Ok(self.admin.get_product_subtree_public_key(&product_id, timeout_ms).await?)
	}

	/// Permanently stop this execution and release its host transport once.
	///
	/// Cleanup failures are returned after connections and execution-owned state have closed.
	pub fn dispose(&self) -> Result<(), HostRejection> {
		let attachment = {
			let mut current = self.attachment.lock().expect("product execution mutex poisoned");
			if self.closed.swap(true, Ordering::AcqRel) {
				return Ok(());
			}
			current.take()
		};
		let result = match attachment {
			Some(attachment) => attachment.stop(),
			None => Ok(()),
		};
		self.adapters.permission_grants.clear();
		self.adapters.chat.close();
		self.adapters.renderer.close();
		self.adapters.renderer_failures.close();
		result
	}

	/// Disconnect the shared authority session and clear its persisted state.
	pub async fn disconnect_session(&self) {
		self.admin.disconnect_session().await;
	}

	/// Observe replacement renderer trees on the newest live connection.
	///
	/// A disconnected execution reports `NotConnected`; a disposed one reports `Closed`.
	pub fn render(
		&self,
		request: latest::ProductRendererRenderRequest,
		observer: Arc<dyn NativeRendererObserver>,
	) -> Result<Arc<BackgroundTask>, ProductRuntimeError> {
		self.require_open()?;
		self.admin.product_runtime().connection().renderer_access()?;
		let attachment = self.attachment.lock().expect("product execution mutex poisoned").clone();
		let control = attachment
			.and_then(|attachment| attachment.live_control())
			.ok_or(ProductRuntimeError::NotConnected)?;
		let context = request.context.clone();
		let stream = control.render(request).map_err(|error| match error {
			ProductRuntimeError::Closed if !self.is_closed() => ProductRuntimeError::NotConnected,
			other => other,
		})?;
		let observer = match &self.decorator {
			Some(decorator) => decorator.decorate(&self.product.product_id, &context, observer),
			None => observer,
		};
		Ok(observe_renderer(stream, observer, self.spawner.clone()))
	}

	/// Deliver a host-authored Chat action, buffering it until the product subscribes.
	pub fn publish_chat_action(
		&self,
		action: latest::HostChatActionSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.require_open()?;
		self.admin.product_runtime().connection().publish_chat_action(action.into())
	}

	/// Deliver an action triggered in a product-rendered body.
	pub fn publish_renderer_action(
		&self,
		item: latest::HostRendererActionSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.require_open()?;
		self.admin.product_runtime().connection().publish_renderer_action(item.into())
	}

	/// Push a host theme replacement to this execution's subscriptions.
	pub fn notify_theme_changed(&self, theme: latest::HostThemeSubscribeItem) {
		self.events.notify_theme_changed(theme);
	}

	/// Push a host locale replacement to this execution's subscriptions.
	pub fn notify_locale_changed(&self, locale: latest::HostLocaleSubscribeItem) {
		self.events.notify_locale_changed(locale);
	}

	/// Push a preimage replacement to this execution's subscriptions.
	pub fn notify_preimage_changed(&self, key: Vec<u8>, value: Option<Vec<u8>>) {
		self.events.notify_preimage_changed(&key, value);
	}

	/// Push a product-wide storage change to every execution sharing its namespace.
	pub fn notify_storage_changed(&self, key: String, value: Option<Vec<u8>>) {
		self.shared_events.notify_storage_changed(&key, value);
	}

	/// Route a JSON-RPC response to its shared or execution-scoped connection.
	pub fn notify_chain_response(&self, connection_id: u32, json: String) {
		self.shared_events.notify_chain_response(connection_id, json.clone());
		if !Arc::ptr_eq(&self.events, &self.shared_events) {
			self.events.notify_chain_response(connection_id, json);
		}
	}

	/// End a chain connection without invalidating unrelated shared connects.
	pub fn notify_chain_closed(&self, connection_id: u32) {
		let shared = self.shared_events.close_chain_if_registered(connection_id);
		let scoped = self.events.close_chain_if_registered(connection_id);
		if !shared && !scoped {
			self.events.note_early_chain_close();
		}
	}

	/// Replace the Chat room list observed by this execution's product.
	pub fn notify_chat_rooms_changed(&self, rooms: Vec<latest::ChatRoom>) {
		self.events.notify_chat_rooms_changed(&self.product.product_id, rooms);
	}
}

impl Drop for ProductExecution {
	fn drop(&mut self) {
		let _ = self.dispose();
	}
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
