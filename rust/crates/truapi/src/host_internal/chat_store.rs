//! Native store access through [`NativeChatStoreExt`] and dispatch through [`UserActionStore`].

use std::sync::Arc;

use futures::future::BoxFuture;

use crate::{
	CancellationToken, ProductId,
	chat_store::{ChatStoreError, PendingChatUserAction, SqliteChatStore, UserActionRegistration},
};

/// Share the native handle's store with product executions.
///
/// Readers and product writes must use the same connection pool and revision stream.
pub trait NativeChatStoreExt {
	/// Return the store already opened by the app.
	fn core(&self) -> Arc<SqliteChatStore>;
}

/// Serialize Worker registration and dispatch with room declaration and deletion.
pub trait UserActionStore {
	/// Read the current host-room registration for readiness only. Dispatch
	/// selects it again under the store's order lock.
	fn registered_connection(&self, product_id: &ProductId, room_id: &str) -> Option<u64>;

	/// Stop waiting on the room gate when the original declaration expires.
	async fn declaration_ended(&self, action: &PendingChatUserAction);

	/// Capture this room declaration before waiting for a Worker or a database read.
	fn product_declaration(&self, product_id: &ProductId, room_id: &str) -> Arc<CancellationToken>;

	/// Select a ready Worker and poll the call once under the declaration lock.
	///
	/// No registration is required. A valid registration supplies only a preference.
	async fn start_product_request<T: Send + 'static>(
		&self,
		origin: &ProductRequestOrigin,
		generation: u32,
		start: impl FnOnce(Option<u64>) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>>;

	/// Register the room. `None` leaves any existing Worker preference intact.
	async fn register_worker(
		&self,
		product_id: &ProductId,
		room_id: &str,
		owner: i64,
		connection: Option<u64>,
		connected: impl Fn() -> bool + Send + 'static,
		registered: impl FnOnce() + Send + 'static,
	) -> Result<UserActionRegistration, ChatStoreError>;

	/// Poll the selected Worker's call once under the original declaration.
	/// Return its answer future outside the store locks, or `None` if stale.
	async fn start_user_action<T: Send + 'static>(
		&self,
		action: &PendingChatUserAction,
		start: impl Fn(u64) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>>;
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
