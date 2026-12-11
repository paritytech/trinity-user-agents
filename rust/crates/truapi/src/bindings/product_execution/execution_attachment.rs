use std::sync::{Arc, Mutex, Weak};

use crate::{FrameSink, ProductRuntime, ProductRuntimeControl, ProductRuntimeError};

use super::super::HostRejection;

/// Creates a protocol connection for one transport's outbound frames.
///
/// A closed execution refuses connections, including handshakes already in flight.
pub trait ProductConnectionFactory: Send + Sync {
	/// Attach a connection or report that its execution ended.
	fn product_runtime(
		&self,
		sink: Arc<dyn FrameSink>,
	) -> Result<Arc<ProductRuntime>, ProductRuntimeError>;
}

impl<Factory> ProductConnectionFactory for Factory
where
	Factory:
		Fn(Arc<dyn FrameSink>) -> Result<Arc<ProductRuntime>, ProductRuntimeError> + Send + Sync,
{
	fn product_runtime(
		&self,
		sink: Arc<dyn FrameSink>,
	) -> Result<Arc<ProductRuntime>, ProductRuntimeError> {
		self(sink)
	}
}

/// Resources retained by an execution's attached transport.
///
/// Cleanup runs after protocol connections have stopped, outside execution locks.
pub trait ExecutionTransport: Send + Sync {
	/// Release the transport, preserving a foreign host's cleanup failure.
	fn stop(&self) -> Result<(), HostRejection>;
}

#[derive(Default)]
struct AttachmentState {
	stopped: bool,
	connections: Vec<Weak<ProductRuntime>>,
	direct: Option<Arc<ProductRuntime>>,
	transport: Option<Arc<dyn ExecutionTransport>>,
}

/// One transport registration and the protocol connections it owns.
///
/// Stopping an attachment does not close its execution's permissions or action channels.
#[derive(Default)]
pub struct ExecutionAttachment {
	state: Mutex<AttachmentState>,
}

impl ExecutionAttachment {
	/// Register a new connection unless this attachment has already stopped.
	///
	/// A connection losing the race with stop is disposed before returning.
	pub fn connect(&self, core: Arc<ProductRuntime>) -> Result<(), ProductRuntimeError> {
		let accepted = {
			let mut state = self.state.lock().expect("execution attachment mutex poisoned");
			if state.stopped {
				false
			} else {
				state.connections.retain(|connection| connection.strong_count() > 0);
				state.connections.push(Arc::downgrade(&core));
				true
			}
		};
		if accepted {
			Ok(())
		} else {
			core.dispose();
			Err(ProductRuntimeError::Closed)
		}
	}

	/// Retain the callback transport's direct frame-ingress connection.
	///
	/// Returns false when cleanup won the race with attachment.
	pub fn set_direct(&self, core: Arc<ProductRuntime>) -> bool {
		let mut state = self.state.lock().expect("execution attachment mutex poisoned");
		if state.stopped {
			return false;
		}
		state.direct = Some(core);
		true
	}

	/// Install cleanup after opening the transport.
	///
	/// If stop raced construction, cleanup runs immediately and the attachment is refused.
	pub fn set_transport(&self, transport: Arc<dyn ExecutionTransport>) -> bool {
		{
			let mut state = self.state.lock().expect("execution attachment mutex poisoned");
			if !state.stopped {
				state.transport = Some(transport);
				return true;
			}
		}
		let _ = transport.stop();
		false
	}

	/// The direct frame-ingress connection, absent for socket transports.
	///
	/// Stopped attachments retain no direct connection.
	pub fn direct(&self) -> Option<Arc<ProductRuntime>> {
		self.state.lock().expect("execution attachment mutex poisoned").direct.clone()
	}

	/// Controls the newest connection that has not ended.
	///
	/// Older live connections remain available when a newer connection hangs up.
	pub fn live_control(&self) -> Option<ProductRuntimeControl> {
		let connections: Vec<_> = self
			.state
			.lock()
			.expect("execution attachment mutex poisoned")
			.connections
			.iter()
			.rev()
			.filter_map(Weak::upgrade)
			.collect();
		connections
			.into_iter()
			.map(|core| core.control())
			.find(|control| !control.is_disposed())
	}

	/// Stop all attached connections before releasing the physical transport once.
	///
	/// Connections and transport cleanup may re-enter this attachment.
	pub fn stop(&self) -> Result<(), HostRejection> {
		let (connections, direct, transport) = {
			let mut state = self.state.lock().expect("execution attachment mutex poisoned");
			if state.stopped {
				return Ok(());
			}
			state.stopped = true;
			let connections: Vec<_> =
				state.connections.drain(..).filter_map(|core| core.upgrade()).collect();
			(connections, state.direct.take(), state.transport.take())
		};
		for core in connections {
			core.dispose();
		}
		if let Some(core) = direct {
			core.dispose();
		}
		match transport {
			Some(transport) => transport.stop(),
			None => Ok(()),
		}
	}
}

impl Drop for ExecutionAttachment {
	fn drop(&mut self) {
		let _ = self.stop();
	}
}
