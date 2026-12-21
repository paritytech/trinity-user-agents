//! Ownership of room registrations and the start of Worker requests.

use std::{
	collections::HashMap,
	sync::{Arc, Weak},
};

use futures::{FutureExt, future, future::BoxFuture};
use rusqlite::params;
use tokio::sync::watch;

use super::{
	ChatRoutes, ChatStoreError, NativeProductRoom, NativeProductRoomObserver,
	PendingChatUserAction, ProductRoomHub, ProductRoomKey, ProductRoomRoutes, RegisteredRoom,
	SqliteChatStore, UserActionOrigin, UserActionOwner, UserActionRegistration, UserActionSink,
	dao, database, product_rooms,
};
use crate::{
	CancellationToken, ProductId,
	host_internal::chat_store::{
		ProductRequestOrigin, RegisteringWorker, RegistrationScope, UserActionStore,
	},
	host_logic::session::SessionState,
};

impl UserActionOrigin {
	/// Capture the owner, signing session and optional registration under one lock.
	pub fn capture(store: &SqliteChatStore, room: Option<(&ProductId, &str)>) -> Option<Self> {
		let routes = store.lock_routes();
		let owner = routes.owner.as_ref()?;
		Some(Self {
			owner: owner.id,
			session: owner.session.lifetime(),
			worker: room.and_then(|(product, room)| owner.worker(product, room)),
			outbox: routes.outbox_session.clone(),
		})
	}

	/// Whether the same runtime and signing session can still serve the operation.
	pub fn is_current(&self, store: &SqliteChatStore) -> bool {
		store.owns_user_actions(self.owner) && self.session.is_some() && !self.expired()
	}

	/// Whether the captured session ended or the original declaration closed.
	pub fn expired(&self) -> bool {
		self.session.as_ref().is_some_and(CancellationToken::is_cancelled) ||
			self.worker.as_ref().is_some_and(|worker| worker.has_changed().is_err())
	}
}

impl UserActionOwner {
	/// Follow Worker changes until the product declares the room again.
	pub fn worker(&self, product: &ProductId, room: &str) -> Option<watch::Receiver<Option<u64>>> {
		Some(self.rooms.get(product)?.get(room)?.worker.subscribe())
	}

	/// Prefer a registered Worker only for the same configuration and live session.
	pub fn preferred_worker(
		&self,
		product: &ProductId,
		room: &str,
		generation: u32,
	) -> Option<u64> {
		let room = self.rooms.get(product)?.get(room)?;
		if room.config_generation != generation ||
			room.preference_session.as_ref().is_none_or(CancellationToken::is_cancelled)
		{
			return None;
		}
		*room.worker.borrow()
	}
}

impl ChatRoutes {
	/// Declarations belong to the store, not the runtime that serves it.
	fn replace_owner(&mut self, mut next: Self) -> Self {
		next.declarations = core::mem::take(&mut self.declarations);
		core::mem::replace(self, next)
	}
}

impl SqliteChatStore {
	/// The rooms of this store whose product keeps their messages.
	pub fn product_rooms(&self) -> Arc<ProductRoomHub> {
		let mut routes = self.lock_routes();
		if let Some(id) = self.worker_owner &&
			routes.owner.as_ref().is_none_or(|owner| owner.id != id)
		{
			return Arc::default();
		}
		routes.product_rooms.hub()
	}

	/// End a host's chat connections when it loses ownership of the store.
	///
	/// The token spans logins. An obsolete Worker cannot watch a new owner's token.
	pub fn owner_retired(&self) -> CancellationToken {
		let routes = self.lock_routes();
		if let Some(id) = self.worker_owner &&
			routes.owner.as_ref().is_none_or(|owner| owner.id != id)
		{
			let retired = CancellationToken::default();
			retired.cancel();
			return retired;
		}
		routes.product_rooms.retired().clone()
	}

	/// Accept rooms that ask this Rust host to show who reacted.
	///
	/// Opt in before sharing the store. This does not change which side
	/// stores messages or which configurations other hosts accept.
	#[must_use]
	pub fn with_reaction_details(mut self) -> Self {
		self.room_support.reaction_details = true;
		self
	}

	/// Open the screen of the room `room_id` of `product_id`, whose product
	/// keeps its messages, as [`super::NativeChatStore::open_product_room`] does, for
	/// a Rust host that holds the store itself.
	pub async fn open_product_room(
		&self,
		product_id: &ProductId,
		room_id: &str,
		observer: Arc<dyn NativeProductRoomObserver>,
	) -> Result<Arc<NativeProductRoom>, ChatStoreError> {
		let key = ProductRoomKey { product_id: product_id.clone(), room_id: room_id.to_owned() };
		product_rooms::open_product_room(self, key, observer).await
	}

	/// End a screen when its room is deleted or declared again.
	///
	/// Capture the declaration before reading the room. Reusing its id does
	/// not extend this lifetime, even if the configuration is identical.
	pub fn room_declaration_ended(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> BoxFuture<'static, ()> {
		let declaration = self.product_declaration(product_id, room_id);
		async move {
			declaration.cancelled().await;
		}
		.boxed()
	}

	/// Hand every user action the store makes from now on to `sink`, and
	/// answer the id of this ownership. It replaces the owner before it: the
	/// host builds a new runtime to replace the old one, which must not keep
	/// the store from it. Rooms the earlier owner registered stop taking the
	/// user-action route until a Worker registers them with the new owner;
	/// actions already handed to the earlier owner stay with it, which sends
	/// none of them from now on.
	pub fn install_user_actions(
		&self,
		sink: UserActionSink,
		session: Arc<SessionState>,
		product_rooms: ProductRoomRoutes,
	) -> i64 {
		// Above 1, which no earlier registration holds, and fresh for each
		// ownership, also across processes.
		let id = i64::try_from(rand::random::<u64>() >> 2).unwrap_or(i64::MAX) + 2;
		let owner = UserActionOwner { id, session, sink, rooms: HashMap::new() };
		let routes = ChatRoutes { owner: Some(owner), product_rooms, ..ChatRoutes::default() };
		let previous = self.lock_routes().replace_owner(routes);
		previous.product_rooms.retired().cancel();
		id
	}

	/// End the ownership `owner`, when it still holds the store. A later
	/// owner keeps the store.
	pub fn release_user_actions(&self, owner: i64) {
		let mut current = self.lock_routes();
		if current.owner.as_ref().is_none_or(|current| current.id != owner) {
			return;
		}
		let previous = current.replace_owner(ChatRoutes::default());
		drop(current);
		previous.product_rooms.retired().cancel();
	}

	/// Whether the ownership `owner` still holds the store's user actions.
	pub fn owns_user_actions(&self, owner: i64) -> bool {
		self.user_action_owner() == Some(owner)
	}

	/// A handle whose writes require `owner` to still hold the store.
	pub fn for_worker(&self, owner: i64) -> Self {
		Self { worker_owner: Some(owner), ..self.clone() }
	}

	/// Register a room for user actions without preferring a Worker connection.
	pub async fn register_user_actions(
		&self,
		product_id: &ProductId,
		room_id: &str,
		owner: i64,
	) -> Result<UserActionRegistration, ChatStoreError> {
		let scope = self.registration_scope(product_id, room_id);
		self.register_worker(
			product_id,
			room_id,
			scope,
			owner,
			RegisteringWorker { connection: None, connected: || true, registered: || {} },
		)
		.await
	}
}

/// Poll once under the ordering lock and return the answer outside it.
pub fn poll_start<T: Send + 'static>(mut answer: BoxFuture<'static, T>) -> BoxFuture<'static, T> {
	match answer.as_mut().now_or_never() {
		Some(result) => Box::pin(future::ready(result)),
		None => answer,
	}
}

impl UserActionStore for SqliteChatStore {
	async fn declaration_ended(&self, action: &PendingChatUserAction) {
		if let Some(mut worker) = action.origin.as_ref().and_then(|origin| origin.worker.clone()) {
			while worker.changed().await.is_ok() {}
		}
	}

	fn registered_connection(&self, product_id: &ProductId, room_id: &str) -> Option<u64> {
		let routes = self.lock_routes();
		let owner = routes.owner.as_ref()?;
		*owner.rooms.get(product_id)?.get(room_id)?.worker.borrow()
	}

	fn product_declaration(&self, product_id: &ProductId, room_id: &str) -> Arc<CancellationToken> {
		let mut routes = self.lock_routes();
		let key = ProductRoomKey { product_id: product_id.clone(), room_id: room_id.to_owned() };
		if let Some(current) = routes.declarations.get(&key).and_then(Weak::upgrade) {
			return current;
		}
		routes.declarations.retain(|_, declaration| declaration.strong_count() > 0);
		let declaration = Arc::new(CancellationToken::default());
		routes.declarations.insert(key, Arc::downgrade(&declaration));
		declaration
	}

	fn registration_scope(&self, product_id: &ProductId, room_id: &str) -> RegistrationScope {
		let declaration = self.product_declaration(product_id, room_id);
		let session = self.lock_routes().owner.as_ref().and_then(|owner| owner.session.lifetime());
		RegistrationScope { declaration, session }
	}

	async fn start_product_request<T: Send + 'static>(
		&self,
		origin: &ProductRequestOrigin,
		generation: u32,
		start: impl FnOnce(Option<u64>) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>> {
		let _order = self.user_action_order.lock().await;
		let routes = self.lock_routes();
		let owner = routes.owner.as_ref().filter(|owner| owner.id == origin.owner)?;
		if origin.session.is_cancelled() || origin.declaration.is_cancelled() {
			return None;
		}
		let preferred = owner.preferred_worker(&origin.product_id, &origin.room_id, generation);
		start(preferred).map(poll_start)
	}

	async fn register_worker(
		&self,
		product_id: &ProductId,
		room_id: &str,
		scope: RegistrationScope,
		owner: i64,
		worker: RegisteringWorker<
			impl Fn() -> bool + Send + 'static,
			impl FnOnce() + Send + 'static,
		>,
	) -> Result<UserActionRegistration, ChatStoreError> {
		let RegisteringWorker { connection, connected, registered } = worker;
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let RegistrationScope { declaration, session: preference_session } = scope;
		let store = self.clone();
		let order = self.user_action_order.lock_arc().await;
		if !connected() ||
			declaration.is_cancelled() ||
			preference_session.as_ref().is_some_and(CancellationToken::is_cancelled)
		{
			return Ok(UserActionRegistration::NotOwner);
		}
		database::complete_write(async move {
			let _order = order;
			let writer = store.clone();
			let registration = store
				.write(move |conn| {
					if !writer.owns_user_actions(owner) {
						return Ok(None);
					}
					let Some(room) = dao::load_room(conn, &product, &room_id)? else {
						return Ok(None);
					};
					conn.execute(
						r#"UPDATE chat_rooms
						   SET user_actions = ?2
						   WHERE chat_key = ?1"#,
						params![room.chat_key, owner],
					)?;
					Ok(Some((product, room_id, room)))
				})
				.await?;
			let Some((product, room_id, room)) = registration else {
				return Ok(if store.owns_user_actions(owner) {
					UserActionRegistration::UnknownRoom
				} else {
					UserActionRegistration::NotOwner
				});
			};
			// A disconnect during COMMIT cannot opt in a new room or displace
			// a live Worker. The order lock still excludes later declarations.
			if !connected() ||
				preference_session.as_ref().is_some_and(CancellationToken::is_cancelled)
			{
				if room.user_actions_owner != owner {
					store
						.write(move |conn| {
							conn.execute(
								r#"
									UPDATE chat_rooms
									SET user_actions = ?2
									WHERE chat_key = ?1 AND user_actions = ?3
								"#,
								params![room.chat_key, room.user_actions_owner, owner],
							)?;
							Ok(())
						})
						.await?;
				}
				return Ok(UserActionRegistration::NotOwner);
			}
			let config_generation = room.config_generation;
			let mut routes = store.lock_routes();
			let Some(current) = routes.owner.as_mut().filter(|current| current.id == owner) else {
				return Ok(UserActionRegistration::NotOwner);
			};
			let rooms = current.rooms.entry(product).or_default();
			if let Some(room) = rooms.get_mut(&room_id) {
				if connection.is_some() {
					room.preference_session = preference_session;
					room.worker.send_replace(connection);
				}
			} else {
				rooms.insert(
					room_id,
					RegisteredRoom {
						config_generation,
						worker: watch::channel(connection).0,
						preference_session,
					},
				);
			}
			drop(routes);
			registered();
			Ok(UserActionRegistration::Registered)
		})
		.await
	}

	async fn start_user_action<T: Send + 'static>(
		&self,
		action: &PendingChatUserAction,
		start: impl Fn(u64) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>> {
		let origin = action.origin.as_ref()?;
		let mut worker = origin.worker.clone()?;
		loop {
			{
				let _order = self.user_action_order.lock().await;
				let routes = self.lock_routes();
				let owner = routes.owner.as_ref().filter(|owner| owner.id == origin.owner)?;
				let room = owner.rooms.get(&action.product_id)?.get(&action.request.room_id)?;
				if room.config_generation != action.config_generation ||
					worker.has_changed().is_err() ||
					action.session()?.is_cancelled()
				{
					return None;
				}
				let connection = *worker.borrow_and_update();
				if let Some(answer) = connection.and_then(&start) {
					return Some(poll_start(answer));
				}
			}
			worker.changed().await.ok()?;
		}
	}
}
