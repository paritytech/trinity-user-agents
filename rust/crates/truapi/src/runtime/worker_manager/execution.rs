//! Calls and transport resources owned by one worker start.

use core::fmt;
use std::sync::{
	Arc, Mutex, OnceLock, Weak,
	atomic::{AtomicBool, Ordering},
};

use truapi::{CallError, Subscription, latest};

use super::{WorkerAttempt, WorkerFailure, WorkerManager};
use crate::{
	BackgroundTask, ProductId, ProductRuntimeError,
	host_core::ConnectionActions,
	host_logic::session::SessionState,
	runtime::{
		chat::chat_access_for,
		renderer::{RendererObserver, deliver_render},
	},
};

/// One product connection of a worker, as its execution calls it.
pub trait WorkerSocket: Send + Sync {
	/// Ask the worker to draw a body over this connection and stream its redraws.
	fn render(
		&self,
		request: latest::ProductRendererRenderRequest,
	) -> Result<
		Subscription<latest::RendererNode, CallError<latest::GenericError>>,
		ProductRuntimeError,
	>;
	/// End this connection.
	fn dispose(&self);
}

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

impl WorkerExecution {
	/// Create the execution that serves `attempt`.
	pub fn new(attempt: WorkerAttempt) -> Arc<Self> {
		Arc::new(Self {
			revoked: Arc::default(),
			attempt,
			endpoint: Mutex::default(),
			chat: OnceLock::new(),
			actions: ConnectionActions::default(),
		})
	}

	/// Set whether this execution may use Chat and who hears its room updates.
	///
	/// The first call decides; later calls change nothing.
	pub fn configure_chat(
		&self,
		session: Arc<SessionState>,
		supported: bool,
		rooms: Option<Weak<dyn WorkerChatRooms>>,
	) {
		self.chat
			.get_or_init(|| Chat { session: Arc::downgrade(&session), supported, rooms });
	}

	/// Retire the attempt whose engine permanently closed its transport.
	///
	/// Closing during `WorkerEngine::start` also revokes the endpoint before the launch returns.
	pub fn report_transport_closed(&self) {
		self.attempt.report_failure(WorkerFailure::TransportClosed);
		self.close();
	}

	/// Revoke this execution and release its registered channels.
	///
	/// Repeated calls leave an already closed endpoint alone.
	pub fn close(&self) {
		self.revoked.store(true, Ordering::Release);
		let (connections, resource) = {
			let mut endpoint = self.endpoint.lock().expect("worker endpoint mutex poisoned");
			if endpoint.closed {
				return;
			}
			endpoint.closed = true;
			(core::mem::take(&mut endpoint.connections), endpoint.transport.take())
		};
		self.actions.close();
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
	pub fn attach_transport(&self, transport: Arc<dyn WorkerTransport>) -> bool {
		let attached = self.attempt.attach(|| {
			let mut endpoint = self.endpoint.lock().expect("worker endpoint mutex poisoned");
			if endpoint.closed {
				return false;
			}
			endpoint.transport = Some(transport.clone());
			true
		});
		if !attached {
			transport.close();
		}
		attached
	}

	/// The flag set once this execution is revoked, shared with its connections.
	pub fn revocation(&self) -> &Arc<AtomicBool> {
		&self.revoked
	}

	/// The action channels every connection of this execution shares.
	pub fn actions(&self) -> ConnectionActions {
		self.actions.clone()
	}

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

	fn live_control(&self) -> Option<Arc<dyn WorkerSocket>> {
		self.endpoint
			.lock()
			.expect("worker endpoint mutex poisoned")
			.connections
			.iter()
			.rev()
			.filter(|connection| connection.live())
			.find_map(|connection| connection.socket.upgrade())
	}

	/// Ask this worker to draw a body and stream its redraws.
	pub fn render(
		&self,
		request: latest::ProductRendererRenderRequest,
	) -> Result<
		Subscription<latest::RendererNode, CallError<latest::GenericError>>,
		ProductRuntimeError,
	> {
		self.check_open()?;
		let control = self.live_control().ok_or(ProductRuntimeError::NotConnected)?;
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
		let stream = self.render(request)?;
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
			chat.session.upgrade().is_some_and(|session| session.current().is_some()),
			chat.supported.then_some(()),
		)?;
		self.actions.chat.publish(action.into())
	}

	/// Deliver an action from a rendered body, buffering it until the worker subscribes.
	pub fn publish_renderer_action(
		&self,
		action: latest::HostRendererActionSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.check_open()?;
		self.actions.renderer.publish(action.into())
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
	/// Deliver a material fallback to the worker that rendered the node.
	pub fn publish_renderer_failure(
		&self,
		item: latest::HostRendererFailureSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.check_open()?;
		self.actions.renderer_failures.publish(item.into())
	}

	/// Whether a registered connection can currently receive calls.
	#[cfg(test)]
	pub fn is_connected(&self) -> bool {
		self.live_control().is_some()
	}

	/// Simulate a live connection in the manager timing tests.
	#[cfg(test)]
	pub fn connected(&self) -> bool {
		self.attempt.connection_changed(true, || Some(true))
	}

	/// Simulate the last connection closing in the manager timing tests.
	#[cfg(test)]
	pub fn disconnected(&self) -> bool {
		self.attempt.connection_changed(false, || Some(false))
	}
}

/// The connection reports its own readiness without keeping its execution or host alive.
pub struct WorkerConnection {
	execution: Weak<WorkerExecution>,
	socket: Weak<dyn WorkerSocket>,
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
		socket: &Arc<dyn WorkerSocket>,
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
		execution.attempt.connection_changed(connected, || {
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
			Some(endpoint.connections.iter().any(|entry| entry.live()))
		});
	}
}
