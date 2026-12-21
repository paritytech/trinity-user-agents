//! Native store access through [`NativeChatStoreExt`] and dispatch through [`UserActionStore`].

use std::sync::Arc;

use futures::future::BoxFuture;

use crate::{
	CancellationToken, ProductId,
	chat_store::{ChatStoreError, PendingChatUserAction, SqliteChatStore, UserActionRegistration},
	latest::ChatFeedUpdate,
};

/// Give native storage access to the payload of a prepared feed update.
///
/// The store reads and applies the same update. Preparing it does not
/// authorize a write; the feed decision must first accept it.
pub trait PreparedChatFeedUpdateExt {
	/// Borrow the original update without copying its message body.
	///
	/// Its message ids match the read used to obtain the decision.
	fn update(&self) -> &ChatFeedUpdate;
}

/// Share the native handle's store with product executions.
///
/// Readers and product writes must use the same connection pool and revision stream.
pub trait NativeChatStoreExt {
	/// Return the store already opened by the app.
	fn core(&self) -> Arc<SqliteChatStore>;
}

/// Serialize Worker registration and dispatch with room declaration and deletion.
///
/// This private extension keeps dispatch off the public store API. The store
/// checks the route and polls the Worker call once under the lock. The first
/// poll must not reenter the store. The runtime waits for the answer outside it.
pub trait UserActionStore {
	/// Read the current host-room registration for readiness only. Dispatch
	/// selects it again under the store's order lock.
	fn registered_connection(&self, product_id: &ProductId, room_id: &str) -> Option<u64>;

	/// Stop waiting on the room gate when the original declaration expires.
	async fn declaration_ended(&self, action: &PendingChatUserAction);

	/// Capture this room declaration before waiting for a Worker or a database read.
	fn product_declaration(&self, product_id: &ProductId, room_id: &str) -> Arc<CancellationToken>;

	/// Capture the room declaration and the signing session before anything
	/// a registration waits on, such as reading the room.
	fn registration_scope(&self, product_id: &ProductId, room_id: &str) -> RegistrationScope;

	/// Select a ready Worker and poll the call once under the declaration lock.
	///
	/// No registration is required. A valid registration supplies only a preference.
	async fn start_product_request<T: Send + 'static>(
		&self,
		origin: &ProductRequestOrigin,
		generation: u32,
		start: impl FnOnce(Option<u64>) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>>;

	/// Register the room for `worker`.
	///
	/// `worker.connected` is checked under the store's order lock and again
	/// after COMMIT, also when the caller dropped the future. A Worker that
	/// disconnected meanwhile registers nothing, and the room keeps its
	/// earlier registration or none. A registration whose declaration or
	/// signing session in `scope` ended before it took the lock, or whose
	/// session ended before COMMIT, registers nothing either: the product
	/// registers the new declaration, or in the new session, itself.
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
	) -> Result<UserActionRegistration, ChatStoreError>;

	/// Poll the selected Worker's call once under the original declaration.
	/// Return its answer future outside the store locks, or `None` if stale.
	async fn start_user_action<T: Send + 'static>(
		&self,
		action: &PendingChatUserAction,
		start: impl Fn(u64) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>>;
}

/// The Worker connection a room registration is for.
pub struct RegisteringWorker<Connected, Registered> {
	/// The connection that takes the room's actions. `None` leaves any
	/// existing Worker preference intact.
	pub connection: Option<u64>,
	/// Whether that connection is still up.
	pub connected: Connected,
	/// Runs once the registration is in memory.
	pub registered: Registered,
}

/// What a registration captures before it waits for anything.
pub struct RegistrationScope {
	/// Ends on the next declaration or deletion of the room.
	pub declaration: Arc<CancellationToken>,
	/// Ends on sign-out or a new sign-in, even to the same account, but not
	/// on a username refresh. `None` while signed out.
	pub session: Option<CancellationToken>,
}

/// The identity of a product-room request before any asynchronous work.
pub struct ProductRequestOrigin {
	/// The runtime that owns the store.
	pub owner: i64,
	/// The product that serves the room.
	pub product_id: ProductId,
	/// The room within that product.
	pub room_id: String,
	/// The signing session that requested the operation.
	pub session: CancellationToken,
	/// Ends on every declaration, even with an unchanged configuration.
	pub declaration: Arc<CancellationToken>,
}
