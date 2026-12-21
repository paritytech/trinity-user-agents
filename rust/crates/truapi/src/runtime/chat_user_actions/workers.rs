//! Installation, Worker links and registration.

use core::{future::Future, pin::pin};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use futures::{future, future::Either};
use tokio::sync::Notify;
use truapi::{CallError, CancellationToken, ProductId, latest};

use super::{
	ChatUserActionLink, ChatUserActions, Installed, ProductRoomRoute, QueuedAction, WorkerLink,
	queue,
};
use crate::{
	Spawner,
	chat_store::{ProductRoomRoutes, SqliteChatStore, UserActionRegistration, UserActionSink},
	host_internal::chat_store::{
		ProductRequestOrigin, RegisteringWorker, RegistrationScope, UserActionStore,
	},
	host_logic::session::SessionState,
	runtime::RuntimeServices,
	time::Timer,
};

impl WorkerLink {
	/// Select a ready Worker for a room that the product stores.
	///
	/// Use the registered connection if ready, otherwise the latest ready connection.
	pub fn product_room(workers: &[Self], preferred: Option<u64>) -> Option<&Self> {
		let mut ready = workers.iter().rev().filter(|worker| worker.product_rooms_ready);
		let latest = ready.next()?;
		Some(ready.find(|worker| Some(worker.connection) == preferred).unwrap_or(latest))
	}
}

impl Installed {
	/// Whether this runtime still owns the store.
	pub fn current(&self) -> bool {
		self.store.owns_user_actions(self.owner)
	}

	/// Discard the answer if the runtime loses ownership.
	pub async fn while_current<T>(&self, request: impl Future<Output = T>) -> Option<T> {
		if !self.current() {
			return None;
		}
		match future::select(self.retired.cancelled(), pin!(request)).await {
			Either::Left(_) => None,
			Either::Right((answer, _)) => self.current().then_some(answer),
		}
	}

	/// Stop waiting when the signing session or runtime ends.
	pub async fn while_signed_in<T>(
		&self,
		session: &CancellationToken,
		request: impl Future<Output = T>,
	) -> Option<T> {
		let current = self.while_current(request);
		match future::select(session.cancelled(), pin!(current)).await {
			Either::Left(_) => None,
			Either::Right((answer, _)) => answer.filter(|_| !session.is_cancelled()),
		}
	}

	/// Stop waiting when the room, signing session or runtime expires.
	pub async fn while_query<T>(
		&self,
		origin: &ProductRequestOrigin,
		request: impl Future<Output = T>,
	) -> Option<T> {
		let current = self.while_current(request);
		let ended = future::select(origin.session.cancelled(), origin.declaration.cancelled());
		match future::select(ended, pin!(current)).await {
			Either::Left(_) => None,
			Either::Right((answer, _)) => answer
				.filter(|_| !origin.session.is_cancelled() && !origin.declaration.is_cancelled()),
		}
	}
}

impl ChatUserActions {
	/// No store yet: every registration answers `Unsupported`. `timer` bounds
	/// the waits for a Worker and for its answer.
	pub fn new(services: Weak<RuntimeServices>, spawner: Spawner, timer: Arc<dyn Timer>) -> Self {
		Self {
			services,
			spawner,
			timer,
			installed: OnceLock::new(),
			links: Mutex::default(),
			link_changes: Notify::new(),
			queues: Mutex::default(),
			room_gates: Mutex::default(),
		}
	}

	/// Send the user actions of `store` from now on, taking them over from
	/// the runtime that sent them before. Set-once; answers whether this call
	/// installed it.
	pub fn install(
		self: &Arc<Self>,
		store: Arc<SqliteChatStore>,
		session: Arc<SessionState>,
	) -> bool {
		let mut installed_now = false;
		self.installed.get_or_init(|| {
			installed_now = true;
			let this = Arc::downgrade(self);
			// A runtime that stopped hands the action back, for the store to
			// refuse.
			let sink: UserActionSink = Box::new(move |action| match this.upgrade() {
				Some(this) => {
					queue::enqueue(this, action.product_id.clone(), QueuedAction::Stored(action));
					None
				},
				None => Some(action),
			});
			let actions = Arc::downgrade(self);
			let rooms = ProductRoomRoutes::new(
				session.clone(),
				Box::new(move |session| {
					Arc::new(ProductRoomRoute { actions: actions.clone(), session })
				}),
			);
			let retired = rooms.retired().clone();
			let owner = store.install_user_actions(sink, session.clone(), rooms);
			Installed { store, session, owner, retired }
		});
		installed_now
	}

	/// The store for this runtime's Workers. Once another runtime takes the
	/// store, these Workers cannot write it, even if still bound to Chat.
	pub fn worker_store(&self) -> Option<Arc<SqliteChatStore>> {
		self.installed
			.get()
			.map(|installed| Arc::new(installed.store.for_worker(installed.owner)))
	}

	/// End ownership at shutdown even while a sender awaits a verdict.
	pub fn release(&self) {
		if let Some(installed) = self.installed.get() {
			installed.store.release_user_actions(installed.owner);
		}
	}

	/// The current declaration of `room_id` of `product_id` and the signing
	/// session, for a registration to capture before it reads the room.
	/// `None` without a store that sends user actions.
	pub fn registration_scope(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Option<RegistrationScope> {
		Some(self.installed.get()?.store.registration_scope(product_id, room_id))
	}

	/// Register `room_id` of `product_id` for user actions, for the Worker
	/// connection `connection` that asked, while the room declaration and
	/// the signing session in `scope` last.
	///
	/// The connection that registered a room last takes its actions. A host
	/// without a store that sends user actions answers `Unsupported`, and so
	/// do a runtime that another one replaced and a connection that is not a
	/// Worker: only a Worker takes user actions, so a room another execution
	/// registered would hold its actions for no one. A Worker that
	/// disconnects before its registration commits also registers nothing,
	/// even when the caller stopped waiting, and so does a registration whose
	/// declaration of the room or signing session ended.
	pub async fn register(
		self: &Arc<Self>,
		product_id: &ProductId,
		connection: u64,
		room_id: &str,
		scope: Option<RegistrationScope>,
	) -> Result<(), CallError<latest::HostChatRegisterUserActionsError>> {
		let (Some(installed), Some(scope)) = (self.installed.get(), scope) else {
			return Err(CallError::Unsupported);
		};
		let actions = self.clone();
		let product = product_id.clone();
		let notify = self.clone();
		match installed
			.store
			.register_worker(
				product_id,
				room_id,
				scope,
				installed.owner,
				RegisteringWorker {
					connection: Some(connection),
					connected: move || actions.is_linked(&product, connection),
					registered: move || notify.link_changes.notify_waiters(),
				},
			)
			.await
		{
			Ok(UserActionRegistration::Registered) => Ok(()),
			Ok(UserActionRegistration::UnknownRoom) => {
				Err(CallError::Domain(latest::HostChatRegisterUserActionsError::UnknownRoom))
			},
			Ok(UserActionRegistration::NotOwner) => Err(CallError::Unsupported),
			Err(error) => Err(CallError::HostFailure { reason: error.to_string() }),
		}
	}

	/// Send the actions of `product_id` through the Worker connection
	/// `connection` once it registers their room.
	pub fn link(&self, product_id: &ProductId, connection: u64, link: Arc<dyn ChatUserActionLink>) {
		let worker = WorkerLink { connection, link, product_rooms_ready: false };
		self.lock_links().entry(product_id.clone()).or_default().push(worker);
		self.link_changes.notify_waiters();
	}

	/// Allow product-room calls after the Worker is ready. A report arriving
	/// after unlink cannot bring a disconnected socket back.
	pub fn product_rooms_ready(
		&self,
		product_id: &ProductId,
		connections: impl IntoIterator<Item = u64>,
	) {
		let mut links = self.lock_links();
		let Some(workers) = links.get_mut(product_id) else { return };
		for connection in connections {
			if let Some(worker) = workers.iter_mut().find(|worker| worker.connection == connection)
			{
				worker.product_rooms_ready = true;
			}
		}
		drop(links);
		self.link_changes.notify_waiters();
	}

	/// Stop sending through the Worker connection `connection`, which ended.
	pub fn unlink(&self, product_id: &ProductId, connection: u64) {
		let mut links = self.lock_links();
		if let Some(workers) = links.get_mut(product_id) {
			workers.retain(|worker| worker.connection != connection);
			if workers.is_empty() {
				links.remove(product_id);
			}
		}
		drop(links);
		self.link_changes.notify_waiters();
	}
}

/// A runtime that stops ends its ownership of the store, unless a later one
/// took the store already.
impl Drop for ChatUserActions {
	fn drop(&mut self) {
		self.release();
	}
}
