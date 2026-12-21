//! Calls and transport resources owned by one worker start.

use core::fmt;
use std::sync::{
	Arc, Mutex, OnceLock, Weak,
	atomic::{AtomicBool, Ordering},
};

use truapi::{CallError, Subscription, latest};

use super::{
	WorkerAttempt, WorkerFailure, WorkerManager,
	readiness::{self, Signal},
};
use crate::{
	BackgroundTask, ProductId, ProductRuntimeError,
	host_core::{ConnectionActions, WorkerSocket},
	host_logic::session::SessionState,
	runtime::{
		chat::chat_access_for,
		renderer::{RendererObserver, deliver_render},
	},
};

/// Owns the platform resource opened for one worker attempt.
pub trait WorkerTransport: Send + Sync {
	/// Release the resource and disconnect its product connections.
	fn close(&self);
}

#[derive(Default)]
struct Endpoint {
	closed: bool,
	transport: Option<Arc<dyn WorkerTransport>>,
	connections: Vec<Arc<WorkerConnection>>,
}

/// The host's room updates for the subscribers of one worker.
pub trait WorkerChatRooms: Send + Sync {
	/// Deliver a full room-list replacement to every live Chat subscriber.
	fn notify_rooms_changed(&self, rooms: Vec<latest::ChatRoom>);
}

struct Chat {
	session: Weak<SessionState>,
	supported: bool,
	rooms: Option<Weak<dyn WorkerChatRooms>>,
}

/// The callable endpoint for one worker attempt, shared by every consumer of its running state.
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Object))]
pub struct WorkerExecution {
	revoked: Arc<AtomicBool>,
	attempt: WorkerAttempt,
	endpoint: Mutex<Endpoint>,
	chat: OnceLock<Chat>,
	actions: ConnectionActions,
}

impl fmt::Debug for WorkerExecution {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("WorkerExecution")
			.field("product", self.product())
			.field("id", &self.id())
			.finish_non_exhaustive()
	}
}

impl PartialEq for WorkerExecution {
	fn eq(&self, other: &Self) -> bool {
		core::ptr::eq(self, other)
	}
}

/// Create the execution that serves `attempt`.
pub fn new(attempt: WorkerAttempt) -> Arc<WorkerExecution> {
	Arc::new(WorkerExecution {
		revoked: Arc::default(),
		attempt,
		endpoint: Mutex::default(),
		chat: OnceLock::new(),
		actions: ConnectionActions::default(),
	})
}

/// Revoke this execution and release its registered channels.
///
/// Repeated calls leave an already closed endpoint alone.
pub fn close(execution: &WorkerExecution) {
	revoke(execution);
	let (connections, resource) = {
		let mut endpoint = execution.endpoint.lock().expect("worker endpoint mutex poisoned");
		if endpoint.closed {
			return;
		}
		endpoint.closed = true;
		(core::mem::take(&mut endpoint.connections), endpoint.transport.take())
	};
	execution.actions.close();
	for socket in connections.into_iter().filter_map(|connection| connection.socket.upgrade()) {
		socket.dispose();
	}
	if let Some(resource) = resource {
		resource.close();
	}
}

/// Keep `transport` open for as long as this execution is.
///
/// Returns false, and closes `transport`, when the attempt was retired first.
pub fn attach_transport(execution: &WorkerExecution, transport: Arc<dyn WorkerTransport>) -> bool {
	let attached = readiness::report(&execution.attempt, || {
		let mut endpoint = execution.endpoint.lock().expect("worker endpoint mutex poisoned");
		if endpoint.closed {
			return None;
		}
		endpoint.transport = Some(transport.clone());
		Some(Signal::Attached)
	});
	if !attached {
		transport.close();
	}
	attached
}

/// Stop this execution from taking calls.
///
/// Its channels and transport stay open until [`close`].
pub fn revoke(execution: &WorkerExecution) {
	execution.revoked.store(true, Ordering::Release);
}

/// The flag set once this execution is revoked, for a connection to read without holding
/// its execution.
pub fn revocation(execution: &WorkerExecution) -> &Arc<AtomicBool> {
	&execution.revoked
}

/// The most recent live socket serves renders and funding calls.
pub fn live_socket(execution: &WorkerExecution) -> Option<Arc<WorkerSocket>> {
	execution
		.endpoint
		.lock()
		.expect("worker endpoint mutex poisoned")
		.connections
		.iter()
		.rev()
		.filter(|connection| connection.live())
		.find_map(|connection| connection.socket.upgrade())
}

/// Every handshaken socket can own a product room, not only the latest one.
#[cfg(not(target_arch = "wasm32"))]
pub fn live_sockets(execution: &WorkerExecution) -> Vec<Arc<WorkerSocket>> {
	execution
		.endpoint
		.lock()
		.expect("worker endpoint mutex poisoned")
		.connections
		.iter()
		.filter(|connection| connection.live())
		.filter_map(|connection| connection.socket.upgrade())
		.collect()
}

/// Bind Chat to the host session and share the execution's action queues across connections.
pub fn prepare_actions(
	execution: &WorkerExecution,
	session: &Arc<SessionState>,
	supported: bool,
	rooms: Option<Weak<dyn WorkerChatRooms>>,
) -> ConnectionActions {
	execution
		.chat
		.get_or_init(|| Chat { session: Arc::downgrade(session), supported, rooms });
	execution.actions.clone()
}

/// Retire an attempt whose engine permanently closed its transport.
///
/// Closing during `WorkerEngine::start` also revokes the endpoint before the launch returns.
pub fn report_transport_closed(execution: &WorkerExecution) {
	execution.attempt.report_failure(WorkerFailure::TransportClosed);
	close(execution);
}

impl WorkerExecution {
	/// The identity of the start that owns this execution.
	pub fn id(&self) -> u64 {
		self.attempt.id()
	}

	/// The product served by this execution.
	pub fn product(&self) -> &ProductId {
		self.attempt.product()
	}

	/// Whether `manager` issued the attempt this execution serves.
	///
	/// Material services belong to one host, so only that host may resolve this worker's trees.
	pub fn issued_by(&self, manager: &WorkerManager) -> bool {
		self.attempt.belongs_to(manager)
	}

	/// Whether this attempt can still receive calls.
	pub fn is_current(&self) -> bool {
		!self.revoked.load(Ordering::Acquire)
	}

	fn check_open(&self) -> Result<(), ProductRuntimeError> {
		if self.is_current() { Ok(()) } else { Err(ProductRuntimeError::Closed) }
	}

	/// Ask this worker to draw a body and stream its redraws.
	pub fn render_stream(
		&self,
		request: latest::ProductRendererRenderRequest,
	) -> Result<
		Subscription<latest::RendererNode, CallError<latest::GenericError>>,
		ProductRuntimeError,
	> {
		self.check_open()?;
		let control = live_socket(self).ok_or(ProductRuntimeError::NotConnected)?;
		control.render(request).map_err(|error| match error {
			ProductRuntimeError::Closed if self.is_current() => ProductRuntimeError::NotConnected,
			other => other,
		})
	}

	/// Deliver this worker's redraws to `observer` until the returned task is dropped.
	///
	/// Delivery runs on the issuing host. Returns `Closed` once that host has shut down or
	/// this attempt is retired, and `NotConnected` while no connection is live.
	pub fn render_to(
		&self,
		request: latest::ProductRendererRenderRequest,
		observer: Arc<dyn RendererObserver>,
	) -> Result<BackgroundTask, ProductRuntimeError> {
		let manager = self.attempt.manager().ok_or(ProductRuntimeError::Closed)?;
		let stream = self.render_stream(request)?;
		Ok(manager.spawner.create_task(deliver_render(stream, observer)))
	}
}

#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
impl WorkerExecution {
	/// Deliver a host-authored Chat action, buffering it until the worker subscribes.
	pub fn publish_chat_action(
		&self,
		action: latest::HostChatActionSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.check_open()?;
		let chat = self.chat.get().ok_or(ProductRuntimeError::Unsupported)?;
		chat_access_for(
			crate::platform::ExecutableKind::Worker,
			chat.session.upgrade().and_then(|session| session.lifetime()),
			chat.supported.then_some(()),
			&self.actions.chat,
		)?
		.streams
		.publish(action)
	}

	/// Forward the host's room update to this execution's Chat subscribers.
	pub fn notify_chat_rooms_changed(
		&self,
		rooms: Vec<latest::ChatRoom>,
	) -> Result<(), ProductRuntimeError> {
		self.check_open()?;
		let receiver = self
			.chat
			.get()
			.and_then(|chat| chat.rooms.as_ref()?.upgrade())
			.ok_or(ProductRuntimeError::Unsupported)?;
		receiver.notify_rooms_changed(rooms);
		Ok(())
	}
}

impl WorkerExecution {
	/// Deliver an action from a rendered body, buffering it until the worker subscribes.
	pub fn publish_renderer_action(
		&self,
		action: latest::HostRendererActionSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.check_open()?;
		self.actions.renderer.publish(action)
	}

	/// Deliver a material fallback to the worker that rendered the node.
	pub fn publish_renderer_failure(
		&self,
		item: latest::HostRendererFailureSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.check_open()?;
		self.actions.renderer_failures.publish(item)
	}

	/// Whether a registered connection can currently receive calls.
	#[cfg(test)]
	pub fn is_connected(&self) -> bool {
		live_socket(self).is_some()
	}

	/// Simulate a live connection in the manager timing tests.
	#[cfg(test)]
	pub fn connected(&self) -> bool {
		readiness::report(&self.attempt, || Some(Signal::Connected(true)))
	}

	/// Simulate the last connection closing in the manager timing tests.
	#[cfg(test)]
	pub fn disconnected(&self) -> bool {
		readiness::report(&self.attempt, || Some(Signal::Connected(false)))
	}
}

/// The connection reports its own readiness without keeping its execution or host alive.
pub struct WorkerConnection {
	execution: Weak<WorkerExecution>,
	socket: Weak<WorkerSocket>,
	disposed: Arc<AtomicBool>,
	reported: OnceLock<()>,
}

impl WorkerConnection {
	/// Register `socket` as a connection of `execution`.
	///
	/// It takes calls once it reports [`Self::connected`]. A closed or retired execution
	/// registers nothing.
	pub fn new(
		execution: &Arc<WorkerExecution>,
		socket: &Arc<WorkerSocket>,
		disposed: Arc<AtomicBool>,
	) -> Arc<Self> {
		let connection = Arc::new(Self {
			execution: Arc::downgrade(execution),
			socket: Arc::downgrade(socket),
			disposed,
			reported: OnceLock::new(),
		});
		let mut endpoint = execution.endpoint.lock().expect("worker endpoint mutex poisoned");
		if !endpoint.closed && execution.is_current() {
			endpoint.connections.retain(|entry| !entry.disposed.load(Ordering::Acquire));
			endpoint.connections.push(connection.clone());
		}
		connection
	}

	fn live(&self) -> bool {
		self.reported.get().is_some() && !self.disposed.load(Ordering::Acquire)
	}

	/// Report that this connection can take the core's calls.
	///
	/// Only the first report counts, and none does after the connection is disposed.
	pub fn connected(self: &Arc<Self>) {
		self.update(true);
	}

	/// Report that this connection ended.
	///
	/// The worker stays available while another connection is live.
	pub fn disconnected(self: &Arc<Self>) {
		self.update(false);
	}

	fn update(self: &Arc<Self>, connected: bool) {
		let Some(execution) = self.execution.upgrade() else { return };
		readiness::report(&execution.attempt, || {
			let mut endpoint = execution.endpoint.lock().expect("worker endpoint mutex poisoned");
			if endpoint.closed {
				return None;
			}
			endpoint.connections.retain(|entry| !entry.disposed.load(Ordering::Acquire));
			if connected {
				if self.disposed.load(Ordering::Acquire) || self.reported.set(()).is_err() {
					return None;
				}
				endpoint.connections.retain(|entry| !Arc::ptr_eq(entry, self));
				endpoint.connections.push(self.clone());
			}
			Some(Signal::Connected(endpoint.connections.iter().any(|entry| entry.live())))
		});
	}
}
