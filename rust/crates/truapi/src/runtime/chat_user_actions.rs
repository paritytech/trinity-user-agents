//! The user actions the core sends to products.
//!
//! A product registers a room with `register_user_actions`. The chat store
//! then decides, in the transaction that keeps a message, an edit, a reaction
//! or a seen mark of the user, that the core tells the product, and hands the
//! action to [`ChatUserActions`]. The actions of one product go out one at a
//! time, in the order the user made them, to the product's Worker once that
//! Worker has registered the room. The verdict on each answer goes back to the
//! store.
//!
//! One runtime at a time owns the store's user actions: the one that installed
//! itself last, until it stops. A room takes the user-action route only while
//! the owner that registered it holds the store, so a runtime that replaces
//! another takes a room once its own Worker registers the room again, and an
//! action never reaches a Worker of the runtime it replaced. The replaced
//! runtime settles the actions it already sent and refuses those it has not.
//!
//! Nothing here keeps an action across a restart or sends it a second time. A
//! new message whose answer is lost is marked `Failed`, which a later receipt
//! still moves on; an edit or a reaction whose answer is lost stays. The log
//! names the outcome, never what the user wrote.

mod queue;
mod workers;

use core::{future::Future, pin::pin, time::Duration};
use std::{
	collections::{HashMap, VecDeque},
	sync::{Arc, Mutex, OnceLock, Weak},
};

use futures::{
	future,
	future::{BoxFuture, Either},
};
use truapi::{CallError, CancellationToken, ProductId, latest};

use crate::{
	Spawner,
	chat_store::{PendingChatUserAction, SqliteChatStore},
	runtime::RuntimeServices,
	time::Timer,
};

/// How long an action waits for a Worker of its product that registered its
/// room. An action no Worker takes in that time was never sent.
const WORKER_READY_LIMIT: Duration = Duration::from_secs(30);

/// Sends user actions to one product Worker.
pub trait ChatUserActionLink: Send + Sync {
	/// Send only while `session` is live. Once sent, await the answer even
	/// if the session ends.
	fn user_action(
		&self,
		request: latest::ProductChatUserActionRequest,
		session: CancellationToken,
	) -> BoxFuture<
		'static,
		Result<
			latest::ProductChatUserActionResponse,
			CallError<latest::ProductChatUserActionError>,
		>,
	>;
}

/// The user actions of every product, on their way to the product Workers.
pub struct ChatUserActions {
	services: Weak<RuntimeServices>,
	spawner: Spawner,
	timer: Arc<dyn Timer>,
	installed: OnceLock<Installed>,
	/// Live connections by product. The store selects the registered one.
	links: Mutex<HashMap<ProductId, Vec<WorkerLink>>>,
	/// The actions of each product not yet sent, in the order the user made
	/// them. A product has an entry while a task sends its actions.
	queues: Mutex<HashMap<ProductId, VecDeque<PendingChatUserAction>>>,
}

/// The store whose user actions this runtime sends, and its ownership of
/// them.
struct Installed {
	store: Arc<SqliteChatStore>,
	owner: i64,
}

/// The Worker connection of one product.
struct WorkerLink {
	connection: u64,
	link: Arc<dyn ChatUserActionLink>,
}

impl ChatUserActions {
	fn is_linked(&self, product_id: &ProductId, connection: u64) -> bool {
		self.lock_links()
			.get(product_id)
			.is_some_and(|workers| workers.iter().any(|worker| worker.connection == connection))
	}

	fn lock_links(&self) -> std::sync::MutexGuard<'_, HashMap<ProductId, Vec<WorkerLink>>> {
		self.links.lock().expect("chat user action links mutex poisoned")
	}

	fn installed(&self) -> &Installed {
		self.installed
			.get()
			.expect("an action reaches the queue only from an installed store")
	}

	/// `future`'s output, or `None` once `limit` passed on the timer first.
	async fn within<T>(&self, limit: Duration, future: impl Future<Output = T>) -> Option<T> {
		match future::select(pin!(future), self.timer.sleep(limit)).await {
			Either::Left((output, _)) => Some(output),
			Either::Right(_) => None,
		}
	}
}

/// How long the core waits for the answer to one action before it treats the
/// outcome as unknown.
const ANSWER_LIMIT: Duration = Duration::from_secs(30);

#[cfg(test)]
mod tests;
