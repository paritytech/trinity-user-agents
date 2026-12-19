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

use core::{future::Future, pin::pin, time::Duration};
use std::{
	collections::{HashMap, VecDeque, hash_map::Entry},
	sync::{Arc, Mutex, OnceLock, Weak},
};

use futures::{
	channel::oneshot,
	future::{self, BoxFuture, Either},
};
use tokio::sync::Notify;
use tracing::warn;
use truapi::{CallError, CancellationToken, ProductId, latest};

use crate::{
	Spawner,
	chat_store::{
		ChatOutboxRoom, ChatStoreError, PendingChatUserAction, ProductRoomActionAnswer,
		ProductRoomLink, ProductRoomPageAnswer, ProductRoomReactionsAnswer, ProductRoomRoutes,
		SqliteChatStore, UserActionRegistration, UserActionSink,
	},
	host_internal::chat_store::{ProductRequestOrigin, UserActionStore},
	host_logic::{
		chat_rooms::{ChatUserActionVerdict, chat_user_action_verdict},
		session::SessionState,
	},
	platform::{
		ChatFieldError, check_chat_identifier, validate_chat_created_message,
		validate_chat_messages_page, validate_chat_messages_query, validate_chat_reactions_answer,
	},
	runtime::{RuntimeServices, WorkerHold},
	time::Timer,
};

/// How long an action waits for a Worker of its product that can take it:
/// the one that registered its room, or for a room the product keeps, any.
/// An action no Worker takes in that time was never sent.
const WORKER_READY_LIMIT: Duration = Duration::from_secs(30);

const SEND_LIMIT: Duration = Duration::from_secs(30);
const ACTION_LIMIT: Duration = Duration::from_secs(10);
const PAGE_LIMIT: Duration = Duration::from_secs(10);
const REACTION_LOOKUP_LIMIT: Duration = Duration::from_secs(5);

fn action_limit(action: &latest::ChatUserAction) -> Duration {
	match action {
		latest::ChatUserAction::NewMessage { .. } | latest::ChatUserAction::SendPayment => {
			SEND_LIMIT
		},
		_ => ACTION_LIMIT,
	}
}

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

impl Installed {
	fn current(&self) -> bool {
		self.store.owns_user_actions(self.owner)
	}

	async fn while_current<T>(&self, request: impl Future<Output = T>) -> Option<T> {
		if !self.current() {
			return None;
		}
		match future::select(self.retired.cancelled(), pin!(request)).await {
			Either::Left(_) => None,
			Either::Right((answer, _)) => self.current().then_some(answer),
		}
	}

	async fn while_signed_in<T>(
		&self,
		session: &CancellationToken,
		request: impl Future<Output = T>,
	) -> Option<T> {
		let current = self.while_current(request);
		match future::select(session.cancelled(), pin!(current)).await {
			Either::Left(_) => None,
			Either::Right((answer, _)) => answer.filter(|_| !session.is_cancelled()),
		}
	}

	async fn while_query<T>(
		&self,
		origin: &ProductRequestOrigin,
		request: impl Future<Output = T>,
	) -> Option<T> {
		let current = self.while_current(request);
		let ended = future::select(origin.session.cancelled(), origin.declaration.cancelled());
		match future::select(ended, pin!(current)).await {
			Either::Left(_) => None,
			Either::Right((answer, _)) => answer
				.filter(|_| !origin.session.is_cancelled() && !origin.declaration.is_cancelled()),
		}
	}
}

/// The Worker connection of one product.
struct WorkerLink {
	connection: u64,
	link: Arc<dyn ChatUserActionLink>,
	product_rooms_ready: bool,
}

impl WorkerLink {
	fn product_room(workers: &[Self], preferred: Option<u64>) -> Option<&Self> {
		let mut ready = workers.iter().rev().filter(|worker| worker.product_rooms_ready);
		let latest = ready.next()?;
		Some(ready.find(|worker| Some(worker.connection) == preferred).unwrap_or(latest))
	}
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
			room_gates: Mutex::default(),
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
					this.enqueue(action.product_id.clone(), QueuedAction::Stored(action));
					None
				},
				None => Some(action),
			});
			let actions = Arc::downgrade(self);
			let rooms = ProductRoomRoutes::new(
				session.clone(),
				Box::new(move |session| {
					Arc::new(ProductRoomRoute { actions: actions.clone(), session })
				}),
			);
			let retired = rooms.retired().clone();
			let owner = store.install_user_actions(sink, session.clone(), rooms);
			Installed { store, session, owner, retired }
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
		self: &Arc<Self>,
		product_id: &ProductId,
		connection: u64,
		room_id: &str,
	) -> Result<(), CallError<latest::HostChatRegisterUserActionsError>> {
		let Some(installed) = self.installed.get() else {
			return Err(CallError::Unsupported);
		};
		let actions = self.clone();
		let product = product_id.clone();
		let notify = self.clone();
		match installed
			.store
			.register_worker(
				product_id,
				room_id,
				installed.owner,
				Some(connection),
				move || actions.is_linked(&product, connection),
				move || notify.link_changes.notify_waiters(),
			)
			.await
		{
			Ok(UserActionRegistration::Registered) => Ok(()),
			Ok(UserActionRegistration::UnknownRoom) => {
				Err(CallError::Domain(latest::HostChatRegisterUserActionsError::UnknownRoom))
			},
			Ok(UserActionRegistration::NotOwner) => Err(CallError::Unsupported),
			Err(error) => Err(CallError::HostFailure { reason: error.to_string() }),
		}
	}

	/// Send the actions of `product_id` through the Worker connection
	/// `connection` once it registers their room.
	pub fn link(&self, product_id: &ProductId, connection: u64, link: Arc<dyn ChatUserActionLink>) {
		let worker = WorkerLink { connection, link, product_rooms_ready: false };
		self.lock_links().entry(product_id.clone()).or_default().push(worker);
		self.link_changes.notify_waiters();
	}

	/// Allow product-room calls after the Worker is ready. A report arriving
	/// after unlink cannot bring a disconnected socket back.
	pub fn product_rooms_ready(
		&self,
		product_id: &ProductId,
		connections: impl IntoIterator<Item = u64>,
	) {
		let mut links = self.lock_links();
		let Some(workers) = links.get_mut(product_id) else { return };
		for connection in connections {
			if let Some(worker) = workers.iter_mut().find(|worker| worker.connection == connection)
			{
				worker.product_rooms_ready = true;
			}
		}
		drop(links);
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
		drop(links);
		self.link_changes.notify_waiters();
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

	fn lock_queues(&self) -> std::sync::MutexGuard<'_, HashMap<ProductId, VecDeque<QueuedAction>>> {
		self.queues.lock().expect("chat user action queues mutex poisoned")
	}

	/// Queue one action behind the earlier actions of its product, and start
	/// sending them if nothing does.
	fn enqueue(self: Arc<Self>, product_id: ProductId, action: QueuedAction) {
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

	/// An ordinary action and a durable send never overlap in the same room.
	fn room_gate(&self, room: ChatOutboxRoom) -> Arc<async_lock::Mutex<()>> {
		let mut gates = self.room_gates.lock().expect("chat room gates mutex poisoned");
		if let Some(gate) = gates.get(&room).and_then(Weak::upgrade) {
			return gate;
		}
		gates.retain(|_, gate| gate.strong_count() != 0);
		let gate = Arc::new(async_lock::Mutex::new(()));
		gates.insert(room, Arc::downgrade(&gate));
		gate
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
			let room_id = match &action {
				QueuedAction::Stored(action) => action.request.room_id.clone(),
				QueuedAction::ProductRoom(action) => action.request.room_id.clone(),
			};
			let gate = self.room_gate(ChatOutboxRoom { product_id: product_id.clone(), room_id });
			let installed = self.installed();
			let _turn = match &action {
				QueuedAction::Stored(action) => match action.session() {
					Some(session) => {
						let ended = installed.store.declaration_ended(action);
						let turn = installed.while_signed_in(session, gate.lock());
						match future::select(pin!(ended), pin!(turn)).await {
							Either::Left(_) => None,
							Either::Right((turn, _)) => turn,
						}
					},
					None => None,
				},
				QueuedAction::ProductRoom(action) => {
					installed.while_query(&action.origin, gate.lock()).await
				},
			};
			match action {
				QueuedAction::Stored(action) => self.send_stored(action).await,
				QueuedAction::ProductRoom(action) => {
					let answer = self.send_to_product_room(&action).await;
					// The screen that sent the action may have closed.
					let _ = action.answer.send(answer);
				},
			}
		}
	}

	/// Send one action of a room the host stores, and write its verdict.
	async fn send_stored(&self, action: PendingChatUserAction) {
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

	/// Send once under the original runtime and session. A session change can
	/// stop a wait for the Worker, never the answer to a dispatched action.
	async fn send(&self, action: &PendingChatUserAction) -> ChatUserActionVerdict {
		let installed = self.installed();
		let replaced = ChatUserActionVerdict::Refused {
			reason: "the runtime or signing session for the action is no longer active",
			product_reason: None,
		};
		let Some(session) = action.session().filter(|session| !session.is_cancelled()) else {
			return replaced;
		};
		if !installed.current() {
			return replaced;
		}
		// Held from the wait for the Worker to the answer, so the Worker stays
		// up for it.
		let _hold = self.hold(&action.product_id);
		let start = self.installed().store.start_user_action(action, |connection| {
			let link = self
				.lock_links()
				.get(&action.product_id)?
				.iter()
				.find(|worker| worker.connection == connection)?
				.link
				.clone();
			Some(link.user_action(action.request.clone(), session.clone()))
		});
		let ready = self.within(WORKER_READY_LIMIT, start);
		let Either::Right((answer, _)) = future::select(session.cancelled(), pin!(ready)).await
		else {
			return replaced;
		};
		let Some(Some(answer)) = answer else {
			return ChatUserActionVerdict::Refused {
				reason: "no Worker could take the action for this room declaration",
				product_reason: None,
			};
		};
		match self.within(action_limit(&action.request.action), answer).await {
			Some(answer) => chat_user_action_verdict(answer),
			None => ChatUserActionVerdict::Unknown { reason: "the product did not answer in time" },
		}
	}

	async fn check_action_room(
		&self,
		action: &ProductRoomAction,
	) -> Result<(), CallError<latest::ProductChatUserActionError>> {
		match self
			.product_room_generation(&action.origin.product_id, &action.request.room_id)
			.await
		{
			Ok(Some(generation)) if generation == action.generation => Ok(()),
			Ok(_) => Err(CallError::Domain(latest::ProductChatUserActionError::NotAvailable)),
			Err(error) => Err(CallError::HostFailure { reason: error.to_string() }),
		}
	}

	/// Send one action of a room the product stores once, while the room
	/// still keeps its messages in the product under the configuration the
	/// user acted in, and screen the answer.
	async fn send_to_product_room(&self, action: &ProductRoomAction) -> ProductRoomActionAnswer {
		let origin = &action.origin;
		let installed = self.installed();
		if origin.session.is_cancelled() ||
			origin.declaration.is_cancelled() ||
			!installed.current() ||
			action.answer.is_canceled()
		{
			return Err(CallError::Unsupported);
		}
		self.check_action_room(action).await?;
		// This version carries no payment, so a payment never reaches the
		// product.
		if matches!(action.request.action, latest::ChatUserAction::SendPayment) {
			return Err(CallError::Unsupported);
		}
		let _hold = self.hold(&origin.product_id);
		let dispatched = self
			.start_product(origin, action.generation, |link| {
				(!action.answer.is_canceled())
					.then(|| link.user_action(action.request.clone(), origin.session.clone()))
			})
			.await
			.ok_or(CallError::Unsupported)?;
		let wait =
			installed.while_current(self.within(action_limit(&action.request.action), dispatched));
		let Either::Right((Some(answer), _)) =
			future::select(origin.declaration.cancelled(), pin!(wait)).await
		else {
			return Err(CallError::Cancelled);
		};
		let answer = answer.unwrap_or_else(|| Err(answer_timed_out()))?;
		match answer {
			latest::ProductChatUserActionResponse::MessageCreated(message) => {
				validate_chat_created_message(message, &self.hop_nodes())
					.map(latest::ProductChatUserActionResponse::MessageCreated)
					.map_err(malformed)
			},
			latest::ProductChatUserActionResponse::Acknowledged => {
				Ok(latest::ProductChatUserActionResponse::Acknowledged)
			},
		}
	}

	/// Ask the product of a room it stores for one page, and screen the
	/// answer. A room that does not keep its messages in the product is
	/// `NotAvailable` without asking.
	async fn product_room_page(
		&self,
		origin: &ProductRequestOrigin,
		request: latest::ProductChatMessagesQueryRequest,
	) -> ProductRoomPageAnswer {
		let request = validate_chat_messages_query(request).map_err(malformed)?;
		let page_size = request.page_size;
		let generation = self.page_generation(&origin.product_id, &request.room_id).await?;
		let _hold = self.hold(&origin.product_id);
		let dispatched = self
			.start_product(origin, generation, |link| {
				Some(link.messages_query(request, origin.session.clone()))
			})
			.await
			.ok_or(CallError::Unsupported)?;
		let page = self
			.within(PAGE_LIMIT, dispatched)
			.await
			.unwrap_or_else(|| Err(answer_timed_out()))?;
		validate_chat_messages_page(page, page_size, &self.hop_nodes()).map_err(malformed)
	}

	async fn page_generation(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<u32, CallError<latest::ProductChatQueryError>> {
		self.product_room_generation(product_id, room_id)
			.await
			.map_err(|error| CallError::HostFailure { reason: error.to_string() })?
			.ok_or(CallError::Domain(latest::ProductChatQueryError::NotAvailable))
	}

	/// Ask the product of a room that declares `reaction_details` who reacted
	/// to one of its messages, and screen the answer. Any other room is
	/// `NotAvailable` without asking.
	async fn product_room_reactions(
		&self,
		origin: &ProductRequestOrigin,
		request: latest::ProductChatReactionsQueryRequest,
	) -> ProductRoomReactionsAnswer {
		let request = latest::ProductChatReactionsQueryRequest {
			room_id: check_chat_identifier("roomId", &request.room_id).map_err(malformed)?,
			message_id: check_chat_identifier("messageId", &request.message_id)
				.map_err(malformed)?,
		};
		let installed = self.installed();
		let generation = match installed.store.room(&origin.product_id, &request.room_id).await {
			Ok(Some(room)) if room.config.product_source && room.config.reaction_details => {
				room.config_generation
			},
			Ok(_) => return Err(CallError::Domain(latest::ProductChatQueryError::NotAvailable)),
			Err(error) => return Err(CallError::HostFailure { reason: error.to_string() }),
		};
		let _hold = self.hold(&origin.product_id);
		let dispatched = self
			.start_product(origin, generation, |link| {
				Some(link.reactions_query(request, origin.session.clone()))
			})
			.await
			.ok_or(CallError::Unsupported)?;
		let answer = self
			.within(REACTION_LOOKUP_LIMIT, dispatched)
			.await
			.unwrap_or_else(|| Err(answer_timed_out()))?;
		validate_chat_reactions_answer(answer).map_err(malformed)
	}

	/// The configuration generation of a room whose product keeps its
	/// messages; `None` for any other room, or a host without a store.
	async fn product_room_generation(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<Option<u32>, ChatStoreError> {
		let Some(installed) = self.installed.get() else {
			return Ok(None);
		};
		let room = installed.store.room(product_id, room_id).await?;
		Ok(room
			.filter(|room| room.config.product_source)
			.map(|room| room.config_generation))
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

	/// A registration only selects among ready Workers of a product room.
	/// The latest ready connection serves a v0.2 room without registration.
	async fn start_product<T: Send + 'static>(
		&self,
		origin: &ProductRequestOrigin,
		generation: u32,
		start: impl FnOnce(Arc<dyn ChatUserActionLink>) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>> {
		let installed = self.installed();
		let ready = async {
			let mut start = Some(start);
			loop {
				let mut changed = pin!(self.link_changes.notified());
				changed.as_mut().enable();
				let answer = installed
					.store
					.start_product_request(origin, generation, |preferred| {
						let link = {
							let links = self.lock_links();
							let workers = links.get(&origin.product_id)?;
							WorkerLink::product_room(workers, preferred)?.link.clone()
						};
						start.take()?(link)
					})
					.await;
				if start.is_none() {
					return answer;
				}
				changed.await;
			}
		};
		let ended = future::select(origin.session.cancelled(), origin.declaration.cancelled());
		let cancelled = future::select(installed.retired.cancelled(), ended);
		let wait = self.within(WORKER_READY_LIMIT, ready);
		match future::select(cancelled, pin!(wait)).await {
			Either::Left(_) => None,
			Either::Right((answer, _)) => answer.flatten(),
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

/// Reaches the products of the rooms that keep their messages, through the
/// same Workers and the same order of actions as the rooms the host stores.
struct ProductRoomRoute {
	actions: Weak<ChatUserActions>,
	session: CancellationToken,
}

impl ProductRoomRoute {
	fn origin(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Option<(Arc<ChatUserActions>, ProductRequestOrigin)> {
		let actions = self.actions.upgrade()?;
		let installed = actions.installed.get()?;
		if self.session.is_cancelled() || !installed.current() {
			return None;
		}
		let origin = ProductRequestOrigin {
			owner: installed.owner,
			product_id: product_id.clone(),
			room_id: room_id.to_owned(),
			session: self.session.clone(),
			declaration: installed.store.product_declaration(product_id, room_id),
		};
		Some((actions, origin))
	}
}

impl ProductRoomLink for ProductRoomRoute {
	fn messages_page(
		&self,
		product_id: &ProductId,
		request: latest::ProductChatMessagesQueryRequest,
	) -> BoxFuture<'static, ProductRoomPageAnswer> {
		let origin = self.origin(product_id, &request.room_id);
		Box::pin(async move {
			let (actions, origin) = origin.ok_or(CallError::Unsupported)?;
			let page = actions.product_room_page(&origin, request);
			actions
				.installed()
				.while_query(&origin, page)
				.await
				.unwrap_or(Err(CallError::Unsupported))
		})
	}

	fn user_action(
		&self,
		product_id: &ProductId,
		generation: u32,
		request: latest::ProductChatUserActionRequest,
	) -> BoxFuture<'static, ProductRoomActionAnswer> {
		let Some((actions, origin)) = self.origin(product_id, &request.room_id) else {
			return Box::pin(future::ready(Err(CallError::Unsupported)));
		};
		let (answer, answered) = oneshot::channel();
		let action = ProductRoomAction { origin, generation, request, answer };
		actions.enqueue(product_id.clone(), QueuedAction::ProductRoom(action));
		// A runtime that stops before the answer drops the sender: the
		// outcome is unknown.
		Box::pin(async move { answered.await.unwrap_or(Err(CallError::Cancelled)) })
	}

	fn reactions(
		&self,
		product_id: &ProductId,
		request: latest::ProductChatReactionsQueryRequest,
	) -> BoxFuture<'static, ProductRoomReactionsAnswer> {
		let origin = self.origin(product_id, &request.room_id);
		Box::pin(async move {
			let (actions, origin) = origin.ok_or(CallError::Unsupported)?;
			let reactions = actions.product_room_reactions(&origin, request);
			actions
				.installed()
				.while_query(&origin, reactions)
				.await
				.unwrap_or(Err(CallError::Unsupported))
		})
	}

	fn hold_worker(&self, product_id: &ProductId) -> Option<WorkerHold> {
		let actions = self.actions.upgrade()?;
		if self.session.is_cancelled() || !actions.installed.get()?.current() {
			return None;
		}
		actions.hold(product_id)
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
