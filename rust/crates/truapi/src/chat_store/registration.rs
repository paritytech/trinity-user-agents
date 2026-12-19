//! Ownership of room registrations and the start of Worker requests.

use std::{
	collections::HashMap,
	sync::{Arc, Weak},
};

use futures::{FutureExt, future, future::BoxFuture};
use rusqlite::{OptionalExtension, params};
use tokio::sync::watch;

use super::{
	ChatRoutes, ChatStoreError, PendingChatUserAction, ProductRoomHub, ProductRoomKey,
	ProductRoomRoutes, RegisteredRoom, SqliteChatStore, UserActionOrigin, UserActionOwner,
	UserActionRegistration, UserActionSink, database,
};
use crate::{
	CancellationToken, ProductId,
	host_internal::chat_store::{ProductRequestOrigin, UserActionStore},
	host_logic::session::SessionState,
};

impl UserActionOrigin {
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
		let routes = ChatRoutes { owner: Some(owner), product_rooms, declarations: HashMap::new() };
		let previous = core::mem::replace(&mut *self.lock_routes(), routes);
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
		let previous = core::mem::take(&mut *current);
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

	/// Register a room of `product_id` for user actions under the ownership
	/// `owner`. The room takes the user-action route while `owner` holds the
	/// store, until the next `create_room` of the room.
	pub async fn register_user_actions(
		&self,
		product_id: &ProductId,
		room_id: &str,
		owner: i64,
	) -> Result<UserActionRegistration, ChatStoreError> {
		self.register_worker(product_id, room_id, owner, None).await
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
		let preferred = owner
			.rooms
			.get(&origin.product_id)
			.and_then(|rooms| rooms.get(&origin.room_id))
			.filter(|room| {
				room.config_generation == generation &&
					room.preference_session
						.as_ref()
						.is_some_and(|session| !session.is_cancelled())
			})
			.and_then(|room| *room.worker.borrow());
		start(preferred).map(poll_start)
	}

	async fn register_worker(
		&self,
		product_id: &ProductId,
		room_id: &str,
		owner: i64,
		connection: Option<u64>,
	) -> Result<UserActionRegistration, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let declaration = self.product_declaration(&product, &room_id);
		let preference_session =
			self.lock_routes().owner.as_ref().and_then(|owner| owner.session.lifetime());
		let store = self.clone();
		let order = self.user_action_order.lock_arc().await;
		if declaration.is_cancelled() ||
			preference_session.as_ref().is_some_and(CancellationToken::is_cancelled)
		{
			return Ok(UserActionRegistration::NotOwner);
		}
		database::complete_write(async move {
			let _order = order;
			let writer = store.clone();
			let registered = store
				.write(move |conn| {
					if !writer.owns_user_actions(owner) {
						return Ok(None);
					}
					let generation = conn
						.query_row(
							r#"
								UPDATE chat_rooms
								SET user_actions = ?3
								WHERE product_id = ?1 AND room_id = ?2
								RETURNING config_generation
							"#,
							params![product.as_str(), room_id, owner],
							|row| row.get::<_, u32>(0),
						)
						.optional()?;
					Ok(generation.map(|generation| (product, room_id, generation)))
				})
				.await?;
			let mut routes = store.lock_routes();
			let Some(current) = routes.owner.as_mut().filter(|current| current.id == owner) else {
				return Ok(UserActionRegistration::NotOwner);
			};
			let Some((product, room_id, config_generation)) = registered else {
				return Ok(UserActionRegistration::UnknownRoom);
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
