//! Installation, Worker links and registration.

use std::sync::{Arc, Mutex, OnceLock, Weak};

use truapi::{CallError, CancellationToken, ProductId, latest};

use super::{ChatUserActionLink, ChatUserActions, Installed, WorkerLink, queue};
use crate::{
	Spawner,
	chat_store::{SqliteChatStore, UserActionRegistration, UserActionSink},
	host_internal::chat_store::UserActionStore,
	host_logic::session::SessionState,
	runtime::RuntimeServices,
	time::Timer,
};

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
			queues: Mutex::default(),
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
					queue::enqueue(this, action);
					None
				},
				None => Some(action),
			});
			let owner = store.install_user_actions(sink, session);
			Installed { store, owner }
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

	/// The current declaration of `room_id` of `product_id`, for a
	/// registration to capture before it reads the room. `None` without a
	/// store that sends user actions.
	pub fn room_declaration(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Option<Arc<CancellationToken>> {
		Some(self.installed.get()?.store.room_declaration(product_id, room_id))
	}

	/// Register `room_id` of `product_id` for user actions, for the Worker
	/// connection `connection` that asked, while `declaration` of the room
	/// lasts.
	///
	/// The connection that registered a room last takes its actions. A host
	/// without a store that sends user actions answers `Unsupported`, and so
	/// do a runtime that another one replaced and a connection that is not a
	/// Worker: only a Worker takes user actions, so a room another execution
	/// registered would hold its actions for no one. A Worker that
	/// disconnects before its registration commits also registers nothing,
	/// even when the caller stopped waiting, and so does a registration whose
	/// declaration of the room ended.
	pub async fn register(
		self: &Arc<Self>,
		product_id: &ProductId,
		connection: u64,
		room_id: &str,
		declaration: Option<Arc<CancellationToken>>,
	) -> Result<(), CallError<latest::HostChatRegisterUserActionsError>> {
		let (Some(installed), Some(declaration)) = (self.installed.get(), declaration) else {
			return Err(CallError::Unsupported);
		};
		let actions = self.clone();
		let product = product_id.clone();
		match installed
			.store
			.register_worker(
				product_id,
				room_id,
				declaration,
				installed.owner,
				Some(connection),
				move || actions.is_linked(&product, connection),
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
		let worker = WorkerLink { connection, link };
		self.lock_links().entry(product_id.clone()).or_default().push(worker);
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
	}
}

/// A runtime that stops ends its ownership of the store, unless a later one
/// took the store already.
impl Drop for ChatUserActions {
	fn drop(&mut self) {
		self.release();
	}
}
