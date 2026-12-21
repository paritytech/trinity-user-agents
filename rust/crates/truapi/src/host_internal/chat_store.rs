//! Native runtime access to the app's chat database through [`NativeChatStoreExt`].

use std::sync::Arc;

use crate::{chat_store::SqliteChatStore, latest::ChatFeedUpdate};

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
