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

use core::{future::Future, pin::pin, time::Duration};
use std::{
	collections::{HashMap, HashSet, VecDeque, hash_map::Entry},
	sync::{Arc, Mutex, OnceLock, Weak},
};

use futures::future::{self, BoxFuture, Either};
use tokio::sync::Notify;
use tracing::warn;
use truapi::{CallError, CancellationToken, ProductId, latest};

use crate::{
	Spawner,
	chat_store::{PendingChatUserAction, SqliteChatStore, UserActionRegistration, UserActionSink},
	host_logic::{
		chat_rooms::{ChatUserActionVerdict, chat_user_action_verdict},
		session::SessionState,
	},
	runtime::{RuntimeServices, WorkerHold},
	time::Timer,
};

/// How long an action waits for a Worker of its product that registered its
/// room. An action no Worker takes in that time was never sent.
const WORKER_READY_LIMIT: Duration = Duration::from_secs(30);

/// How long the core waits for the answer to one action before it treats the
/// outcome as unknown.
const ANSWER_LIMIT: Duration = Duration::from_secs(30);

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
		Result<latest::ProductChatUserActionResponse, CallError<latest::ProductChatUserActionError>>,
	>;
}

/// The user actions of every product, on their way to the product Workers.
pub struct ChatUserActions {
	services: Weak<RuntimeServices>,
	spawner: Spawner,
	timer: Arc<dyn Timer>,
	installed: OnceLock<Installed>,
	/// The Worker connections of each product. At most one of them holds a
	/// room: the one that registered it last.
	links: Mutex<HashMap<ProductId, Vec<WorkerLink>>>,
	link_changes: Notify,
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

/// The Worker connection of one product, and the rooms it registered.
struct WorkerLink {
	connection: u64,
	link: Arc<dyn ChatUserActionLink>,
	rooms: HashSet<String>,
}

impl ChatUserActions {
	/// No store yet: every registration answers `Unsupported`. `timer` bounds
	/// the waits for a Worker and for its answer.
	pub fn new(services: Weak<RuntimeServices>, spawner: Spawner, timer: Arc<dyn Timer>) -> Self {
		Self {
			services,
			spawner,
			timer,
			installed: OnceLock::new(),
			links: Mutex::default(),
			link_changes: Notify::new(),
			queues: Mutex::default(),
		}
	}

	/// Send the user actions of `store` from now on, taking them over from
	/// the runtime that sent them before. Set-once; answers whether this call
	/// installed it.
	pub fn install(
		self: &Arc<Self>,
		store: Arc<SqliteChatStore>,
		session: Arc<SessionState>,
	) -> bool {
		let mut installed_now = false;
		self.installed.get_or_init(|| {
			installed_now = true;
			let this = Arc::downgrade(self);
			// A runtime that stopped hands the action back, for the store to
			// refuse.
			let sink: UserActionSink = Box::new(move |action| match this.upgrade() {
				Some(this) => {
					this.enqueue(action);
					None
				},
				None => Some(action),
			});
			let owner = store.install_user_actions(sink, session);
			Installed { store, owner }
		});
		installed_now
	}

	/// The store for this runtime's Workers. Once another runtime takes the
	/// store, these Workers cannot write it, even if still bound to Chat.
	pub fn worker_store(&self) -> Option<Arc<SqliteChatStore>> {
		self.installed
			.get()
			.map(|installed| Arc::new(installed.store.for_worker(installed.owner)))
	}

	/// End ownership at shutdown even while a sender awaits a verdict.
	pub fn release(&self) {
		if let Some(installed) = self.installed.get() {
			installed.store.release_user_actions(installed.owner);
		}
	}

	/// Register `room_id` of `product_id` for user actions, for the Worker
	/// connection `connection` that asked.
	///
	/// The connection that registered a room last takes its actions. A host
	/// without a store that sends user actions answers `Unsupported`, and so
	/// do a runtime that another one replaced and a connection that is not a
	/// Worker: only a Worker takes user actions, so a room another execution
	/// registered would hold its actions for no one.
	pub async fn register(
		&self,
		product_id: &ProductId,
		connection: u64,
		room_id: &str,
	) -> Result<(), CallError<latest::HostChatRegisterUserActionsError>> {
		let Some(installed) = self.installed.get() else {
			return Err(CallError::Unsupported);
		};
		if !self.is_linked(product_id, connection) {
			return Err(CallError::Unsupported);
		}
		match installed.store.register_user_actions(product_id, room_id, installed.owner).await {
			Ok(UserActionRegistration::Registered) => {},
			Ok(UserActionRegistration::UnknownRoom) => {
				return Err(CallError::Domain(latest::HostChatRegisterUserActionsError::UnknownRoom));
			},
			Ok(UserActionRegistration::NotOwner) => return Err(CallError::Unsupported),
			Err(error) => return Err(CallError::HostFailure { reason: error.to_string() }),
		}
		for worker in self.lock_links().get_mut(product_id).into_iter().flatten() {
			if worker.connection == connection {
				worker.rooms.insert(room_id.to_owned());
			} else {
				worker.rooms.remove(room_id);
			}
		}
		self.link_changes.notify_waiters();
		Ok(())
	}

	/// Send the actions of `product_id` through the Worker connection
	/// `connection` once it registers their room.
	pub fn link(&self, product_id: &ProductId, connection: u64, link: Arc<dyn ChatUserActionLink>) {
		let worker = WorkerLink { connection, link, rooms: HashSet::new() };
		self.lock_links().entry(product_id.clone()).or_default().push(worker);
		self.link_changes.notify_waiters();
	}

	/// Stop sending through the Worker connection `connection`, which ended.
	pub fn unlink(&self, product_id: &ProductId, connection: u64) {
		let mut links = self.lock_links();
		if let Some(workers) = links.get_mut(product_id) {
			workers.retain(|worker| worker.connection != connection);
			if workers.is_empty() {
				links.remove(product_id);
			}
		}
	}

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

	fn lock_queues(
		&self,
	) -> std::sync::MutexGuard<'_, HashMap<ProductId, VecDeque<PendingChatUserAction>>> {
		self.queues.lock().expect("chat user action queues mutex poisoned")
	}

	/// Queue one action behind the earlier actions of its product, and start
	/// sending them if nothing does.
	fn enqueue(self: Arc<Self>, action: PendingChatUserAction) {
		let product_id = action.product_id.clone();
		match self.lock_queues().entry(product_id.clone()) {
			Entry::Occupied(mut queue) => {
				queue.get_mut().push_back(action);
				return;
			},
			Entry::Vacant(queue) => {
				queue.insert(VecDeque::from([action]));
			},
		}
		let spawner = self.spawner.clone();
		spawner.spawn(async move { self.send_queued(product_id).await });
	}

	/// Send the queued actions of `product_id` one after another until none
	/// is left.
	async fn send_queued(&self, product_id: ProductId) {
		loop {
			let action = {
				let mut queues = self.lock_queues();
				let Some(queue) = queues.get_mut(&product_id) else {
					return;
				};
				match queue.pop_front() {
					Some(action) => action,
					None => {
						queues.remove(&product_id);
						return;
					},
				}
			};
			let verdict = self.send(&action).await;
			let room_id = action.request.room_id.clone();
			let kind = action.kind();
			match &verdict {
				ChatUserActionVerdict::Accepted => {},
				ChatUserActionVerdict::Refused { reason, .. } => {
					warn!(%room_id, kind, %reason, "the product refused a chat user action");
				},
				ChatUserActionVerdict::Unknown { reason } => {
					warn!(%room_id, kind, %reason, "a chat user action has no known outcome");
				},
			}
			if let Err(error) = self.installed().store.settle_user_action(action, verdict).await {
				warn!(%room_id, kind, %error, "the chat store did not keep a user action verdict");
			}
		}
	}

	/// Send once under the original runtime and session. A session change can
	/// stop a wait for the Worker, never the answer to a dispatched action.
	async fn send(&self, action: &PendingChatUserAction) -> ChatUserActionVerdict {
		let session_ended = ChatUserActionVerdict::Refused {
			reason: "the signing session for the action is no longer active",
			product_reason: None,
		};
		let Some(session) = action.session().filter(|session| !session.is_cancelled()) else {
			return session_ended;
		};
		let services = self.services.upgrade();
		// Held from the wait for the Worker to the answer, so the Worker stays
		// up for it.
		let _hold = services.and_then(|services| {
			WorkerHold::acquire(&services, &action.product_id)
				.inspect_err(|error| warn!(%error, "chat user action for an unserved product"))
				.ok()
		});
		let ready = self.within(
			WORKER_READY_LIMIT,
			self.ready_link(&action.product_id, &action.request.room_id),
		);
		let Either::Right((link, _)) = future::select(session.cancelled(), pin!(ready)).await
		else {
			return session_ended;
		};
		let Some(link) = link else {
			return ChatUserActionVerdict::Refused {
				reason: "no Worker of the product registered the room in time",
				product_reason: None,
			};
		};
		let installed = self.installed();
		if !installed.store.owns_user_actions(installed.owner) {
			return ChatUserActionVerdict::Refused {
				reason: "another runtime took the store's user actions",
				product_reason: None,
			};
		}
		if session.is_cancelled() {
			return session_ended;
		}
		let answer = link.user_action(action.request.clone(), session.clone());
		match self.within(ANSWER_LIMIT, answer).await {
			Some(answer) => chat_user_action_verdict(answer),
			None => ChatUserActionVerdict::Unknown {
				reason: "the product did not answer in time",
			},
		}
	}

	/// `future`'s output, or `None` once `limit` passed on the timer first.
	async fn within<T>(&self, limit: Duration, future: impl Future<Output = T>) -> Option<T> {
		match future::select(pin!(future), self.timer.sleep(limit)).await {
			Either::Left((output, _)) => Some(output),
			Either::Right(_) => None,
		}
	}

	/// The Worker link of `product_id` once its connection registered
	/// `room_id`.
	async fn ready_link(&self, product_id: &ProductId, room_id: &str) -> Arc<dyn ChatUserActionLink> {
		loop {
			let mut changed = pin!(self.link_changes.notified());
			changed.as_mut().enable();
			let ready = self.lock_links().get(product_id).and_then(|workers| {
				let registered = workers.iter().find(|worker| worker.rooms.contains(room_id));
				registered.map(|worker| worker.link.clone())
			});
			if let Some(link) = ready {
				return link;
			}
			changed.await;
		}
	}
}

/// A runtime that stops ends its ownership of the store, unless a later one
/// took the store already.
impl Drop for ChatUserActions {
	fn drop(&mut self) {
		self.release();
	}
}

#[cfg(test)]
mod tests;
