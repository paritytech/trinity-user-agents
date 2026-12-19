//! Native store access through [`NativeChatStoreExt`] and dispatch through [`UserActionStore`].

use std::sync::Arc;

use futures::future::BoxFuture;

use crate::{
	ProductId,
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
	/// Register the room. `None` leaves any existing Worker preference intact.
	async fn register_worker(
		&self,
		product_id: &ProductId,
		room_id: &str,
		owner: i64,
		connection: Option<u64>,
	) -> Result<UserActionRegistration, ChatStoreError>;

	/// Poll the selected Worker's call once under the original declaration.
	/// Return its answer future outside the store locks, or `None` if stale.
	async fn start_user_action<T: Send + 'static>(
		&self,
		action: &PendingChatUserAction,
		start: impl Fn(u64) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>>;
}
