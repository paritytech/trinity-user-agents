//! Native runtime access to the app's chat database through [`NativeChatStoreExt`].

use std::sync::Arc;

use crate::chat_store::SqliteChatStore;

/// Share the native handle's store with product executions.
///
/// Readers and product writes must use the same connection pool and revision stream.
pub trait NativeChatStoreExt {
	/// Return the store already opened by the app.
	fn core(&self) -> Arc<SqliteChatStore>;
}
