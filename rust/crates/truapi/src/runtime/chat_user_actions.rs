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
//! A room whose product keeps its messages needs no registration: since v0.2,
//! declaring it with `product_source` means the product answers its user
//! actions and pages, so a product built before `register_user_actions` keeps
//! working. The open screen of the room hands its actions to the same queue.
//! They, its pages and its reaction queries go to the Worker that registered
//! the room, else the product's latest ready Worker. The answer goes back to the
//! screen, and the store keeps nothing of it.
//!
//! One runtime at a time owns the store's user actions: the one that installed
//! itself last, until it stops. A host-stored room takes the user-action route while
//! the owner that registered it holds the store, so a runtime that replaces
//! another takes a room once its own Worker registers the room again, and an
//! action never reaches a Worker of the runtime it replaced. The replaced
//! runtime settles the actions it already sent and refuses those it has not.
//!
//! The signed-in session's outbox keeps sends and changes to pending messages
//! across restarts. Only a new message retries an ambiguous result. Other
//! actions use the one-shot queue.

mod outbox;
mod product_rooms;
mod queue;
mod workers;

use core::{future::Future, pin::pin, time::Duration};
use std::{
	collections::{HashMap, VecDeque},
	sync::{Arc, Mutex, OnceLock, Weak},
};

use futures::{
	channel::oneshot,
	future,
	future::{BoxFuture, Either},
};
use tokio::sync::Notify;
use tracing::warn;
use truapi::{CallError, CancellationToken, ProductId, latest};

use crate::{
	Spawner,
	chat_store::{ChatOutboxRoom, PendingChatUserAction, ProductRoomActionAnswer, SqliteChatStore},
	host_internal::chat_store::ProductRequestOrigin,
	host_logic::session::SessionState,
	platform::ChatFieldError,
	runtime::{RuntimeServices, WorkerHold},
	time::Timer,
};

/// How long an action waits for a Worker of its product that can take it:
/// the one that registered its room, or for a room the product keeps, any.
/// An action no Worker takes in that time was never sent.
const WORKER_READY_LIMIT: Duration = Duration::from_secs(30);

const SEND_LIMIT: Duration = Duration::from_secs(30);
const ACTION_LIMIT: Duration = Duration::from_secs(10);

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

	/// Ask the Worker for one page of a room its product keeps, and await its
	/// one answer.
	fn messages_query(
		&self,
		request: latest::ProductChatMessagesQueryRequest,
		session: CancellationToken,
	) -> BoxFuture<
		'static,
		Result<latest::ProductChatMessagesQueryResponse, CallError<latest::ProductChatQueryError>>,
	>;

	/// Ask the Worker who reacted to one message, and await its one answer.
	fn reactions_query(
		&self,
		request: latest::ProductChatReactionsQueryRequest,
		session: CancellationToken,
	) -> BoxFuture<
		'static,
		Result<latest::ProductChatReactionsQueryResponse, CallError<latest::ProductChatQueryError>>,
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
	link_changes: Notify,
	/// The actions of each product not yet sent, in the order the user made
	/// them. A product has an entry while a task sends its actions.
	queues: Mutex<HashMap<ProductId, VecDeque<QueuedAction>>>,
	room_gates: Mutex<HashMap<ChatOutboxRoom, Weak<async_lock::Mutex<()>>>>,
}

/// The store whose user actions this runtime sends, and its ownership of
/// them.
struct Installed {
	store: Arc<SqliteChatStore>,
	session: Arc<SessionState>,
	owner: i64,
	retired: CancellationToken,
}

/// The Worker connection of one product.
struct WorkerLink {
	connection: u64,
	link: Arc<dyn ChatUserActionLink>,
	product_rooms_ready: bool,
}

/// One action of the user on its way to a product.
enum QueuedAction {
	/// An action the store made in a room the host stores. Its verdict goes
	/// back to the store.
	Stored(PendingChatUserAction),
	/// An action in a room the product stores. Its answer goes back to the
	/// screen that sent it.
	ProductRoom(ProductRoomAction),
}

struct ProductRoomAction {
	origin: ProductRequestOrigin,
	/// The configuration generation of the room when the user acted.
	generation: u32,
	request: latest::ProductChatUserActionRequest,
	answer: oneshot::Sender<ProductRoomActionAnswer>,
}

/// Reaches the products of the rooms that keep their messages, through the
/// same Workers and the same order of actions as the rooms the host stores.
struct ProductRoomRoute {
	actions: Weak<ChatUserActions>,
	session: CancellationToken,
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

	/// Keep the Worker of `product_id` up while the result is held.
	fn hold(&self, product_id: &ProductId) -> Option<WorkerHold> {
		let services = self.services.upgrade()?;
		WorkerHold::acquire(&services, product_id)
			.inspect_err(|error| warn!(%error, "chat user action for an unserved product"))
			.ok()
	}

	/// The HOP nodes a media item of a product message may name.
	fn hop_nodes(&self) -> Vec<String> {
		self.services
			.upgrade()
			.map(|services| services.stack().hop_nodes().to_vec())
			.unwrap_or_default()
	}

	/// `future`'s output, or `None` once `limit` passed on the timer first.
	async fn within<T>(&self, limit: Duration, future: impl Future<Output = T>) -> Option<T> {
		match future::select(pin!(future), self.timer.sleep(limit)).await {
			Either::Left((output, _)) => Some(output),
			Either::Right(_) => None,
		}
	}
}

fn answer_timed_out<E>() -> CallError<E> {
	CallError::HostFailure { reason: "the product did not answer in time".to_owned() }
}

fn malformed<E>(error: ChatFieldError) -> CallError<E> {
	CallError::MalformedFrame { reason: error.to_string() }
}

#[cfg(test)]
mod tests;
