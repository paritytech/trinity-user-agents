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
	/// The current declaration of `room_id` of `product_id`. Capture it
	/// before anything a registration waits on, such as reading the room.
	fn room_declaration(&self, product_id: &ProductId, room_id: &str) -> Arc<CancellationToken>;

	/// Register the room. `None` leaves any existing Worker preference intact.
	///
	/// `connected` is checked under the store's order lock and again after
	/// COMMIT, also when the caller dropped the future. A Worker that
	/// disconnected meanwhile registers nothing, and the room keeps its
	/// earlier registration or none. A registration whose `declaration`
	/// ended before it took the lock registers nothing either: the product
	/// registers the new declaration itself.
	async fn register_worker(
		&self,
		product_id: &ProductId,
		room_id: &str,
		declaration: Arc<CancellationToken>,
		owner: i64,
		connection: Option<u64>,
		connected: impl Fn() -> bool + Send + 'static,
	) -> Result<UserActionRegistration, ChatStoreError>;

	/// Poll the selected Worker's call once under the original declaration.
	/// Return its answer future outside the store locks, or `None` if stale.
	async fn start_user_action<T: Send + 'static>(
		&self,
		action: &PendingChatUserAction,
		start: impl Fn(u64) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>>;
}
