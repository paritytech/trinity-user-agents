use std::sync::Arc;

use crate::{
	bindings::native::{
		NativeMaterialsObserver, NativeMaterialsResolution, material_language, resolve_materials,
	},
	latest,
};

use super::{ExecutionAttachError, ProductExecution, execution_attachment::ExecutionTransport};
use crate::{
	ProductRuntimeError,
	bindings::{
		HostCallbacks, HostRejection,
		native::{SharedWsBridge, WsBridgeEndpoint, WsBridgeStartError, forward_bridge_event},
	},
};

#[uniffi::export]
impl ProductExecution {
	/// Follow the materials drawn by this execution and report its fallbacks.
	///
	/// Cancelling the returned handle stops observation and pending material fetches.
	pub fn resolve_materials(
		&self,
		tree: latest::RendererNode,
		context: latest::RenderContext,
		float_filterable: bool,
		observer: Box<dyn NativeMaterialsObserver>,
	) -> Arc<NativeMaterialsResolution> {
		let connection = self.admin.product_runtime().connection().clone();
		let reported = context.clone();
		let failures = Box::new(move |failure: crate::NodeFallback| {
			let _ = connection.publish_renderer_failure(failure.report(reported.clone()).into());
		});
		let resolution = self.admin.product_runtime().connection().services().resolve_materials(
			&tree,
			&context,
			material_language(),
			float_filterable,
			failures,
		);
		resolve_materials(resolution, observer.into(), &self.spawner)
	}
}

struct WsRegistration {
	bridge: Arc<SharedWsBridge>,
	token: String,
}

impl ExecutionTransport for WsRegistration {
	fn stop(&self) -> Result<(), HostRejection> {
		self.bridge.revoke(&self.token);
		Ok(())
	}
}

#[uniffi::export]
impl SharedWsBridge {
	/// Attach an execution to the shared listener with its own token and event callback.
	///
	/// Refuses an already attached or disposed execution. The first attachment chooses the port.
	pub fn start(
		self: Arc<Self>,
		execution: Arc<ProductExecution>,
		bind_port: u16,
		callbacks: Arc<dyn HostCallbacks>,
	) -> Result<WsBridgeEndpoint, WsBridgeStartError> {
		let attachment = execution.begin_attachment().map_err(|error| match error {
			ExecutionAttachError::AlreadyAttached => WsBridgeStartError::AlreadyRunning,
			ExecutionAttachError::Closed => WsBridgeStartError::Io(error.to_string()),
		})?;
		let weak_execution = Arc::downgrade(&execution);
		let weak_attachment = Arc::downgrade(&attachment);
		let factory = Arc::new(move |sink| {
			let execution = weak_execution.upgrade().ok_or(ProductRuntimeError::Closed)?;
			let attachment = weak_attachment.upgrade().ok_or(ProductRuntimeError::Closed)?;
			execution.attach_connection(&attachment, sink)
		});
		let logger = Arc::new(move |event| forward_bridge_event(callbacks.as_ref(), event));
		let endpoint = match self.register(bind_port, factory, logger) {
			Ok(endpoint) => endpoint,
			Err(error) => {
				let _ = execution.detach(&attachment);
				return Err(error);
			},
		};
		let registration = Arc::new(WsRegistration { bridge: self, token: endpoint.token.clone() });
		if attachment.set_transport(registration) {
			Ok(endpoint)
		} else {
			let _ = execution.detach(&attachment);
			Err(WsBridgeStartError::Io("product execution is closed".to_string()))
		}
	}

	/// Revoke an execution's attachment without closing its grants or action channels.
	///
	/// The execution may start again with a fresh token.
	pub fn stop(&self, execution: Arc<ProductExecution>) {
		let _ = execution.stop_transport();
	}
}

impl ProductExecution {
	/// Detach the current transport while retaining execution state for a later connection.
	///
	/// Host cleanup failures are returned after protocol connections have stopped.
	fn stop_transport(&self) -> Result<(), HostRejection> {
		let attachment = self.attachment.lock().expect("product execution mutex poisoned").take();
		match attachment {
			Some(attachment) => attachment.stop(),
			None => Ok(()),
		}
	}
}
