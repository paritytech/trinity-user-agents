//! Calls and transport resources owned by one worker start.

use std::{
	fmt,
	sync::{
		Arc, Mutex, OnceLock, Weak,
		atomic::{AtomicBool, Ordering},
	},
};

use truapi::{CallError, Subscription, latest};

use super::{WorkerAttempt, WorkerFailure, WorkerManager, readiness};
use crate::{
	BackgroundTask, ProductId, ProductRuntimeError,
	host_core::ConnectionActions,
	host_logic::session::SessionState,
	runtime::{
		chat::chat_access_for,
		renderer::{RendererObserver, deliver_render},
	},
};

pub trait WorkerSocket: Send + Sync {
	fn render(
		&self,
		request: latest::ProductRendererRenderRequest,
	) -> Result<Subscription<latest::RendererNode, CallError<latest::GenericError>>, ProductRuntimeError>;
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

pub fn new(attempt: WorkerAttempt) -> Arc<WorkerExecution> {
	Arc::new(WorkerExecution {
		revoked: Arc::default(),
		attempt,
		endpoint: Mutex::default(),
		chat: OnceLock::new(),
		actions: ConnectionActions::default(),
	})
}

pub fn configure_chat(
	execution: &WorkerExecution,
	session: Arc<SessionState>,
	supported: bool,
	rooms: Option<Weak<dyn WorkerChatRooms>>,
) {
	execution
		.chat
		.get_or_init(|| Chat { session: Arc::downgrade(&session), supported, rooms });
}

/// Retire the attempt whose engine permanently closed its transport.
///
/// Closing during `WorkerEngine::start` also revokes the endpoint before the launch returns.
pub fn report_transport_closed(execution: &WorkerExecution) {
	readiness::report_failure(&execution.attempt, WorkerFailure::TransportClosed);
	close(execution);
}

/// Revoke an execution and release its registered channels.
///
/// Repeated calls leave an already closed endpoint alone.
pub fn close(execution: &WorkerExecution) {
	execution.revoked.store(true, Ordering::Release);
	let (connections, resource) = {
		let mut endpoint = execution.endpoint.lock().expect("worker endpoint mutex poisoned");
		if endpoint.closed {
			return;
		}
		endpoint.closed = true;
		(std::mem::take(&mut endpoint.connections), endpoint.transport.take())
	};
	execution.actions.close();
	for socket in connections.into_iter().filter_map(|connection| connection.socket.upgrade()) {
		socket.dispose();
	}
	if let Some(resource) = resource {
		resource.close();
	}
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
		std::ptr::eq(self, other)
	}
}

impl Eq for WorkerExecution {}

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
		readiness::belongs_to(&self.attempt, manager)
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
	) -> Result<Subscription<latest::RendererNode, CallError<latest::GenericError>>, ProductRuntimeError>
	{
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
		readiness::connection_changed(&self.attempt, true, || Some(true))
	}

	/// Simulate the last connection closing in the manager timing tests.
	#[cfg(test)]
	pub fn disconnected(&self) -> bool {
		readiness::connection_changed(&self.attempt, false, || Some(false))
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

	pub fn connected(self: &Arc<Self>) {
		self.update(true);
	}

	pub fn disconnected(self: &Arc<Self>) {
		self.update(false);
	}

	fn update(self: &Arc<Self>, connected: bool) {
		let Some(execution) = self.execution.upgrade() else { return };
		readiness::connection_changed(&execution.attempt, connected, || {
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

pub fn attach_transport(execution: &WorkerExecution, transport: Arc<dyn WorkerTransport>) -> bool {
	let attached = readiness::attach(&execution.attempt, || {
		let mut endpoint = execution.endpoint.lock().expect("worker endpoint mutex poisoned");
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

pub fn revocation(execution: &WorkerExecution) -> &Arc<AtomicBool> {
	&execution.revoked
}

pub fn actions(execution: &WorkerExecution) -> ConnectionActions {
	execution.actions.clone()
}
