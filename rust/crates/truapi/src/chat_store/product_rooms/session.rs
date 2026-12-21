//! The open screen of one room whose product keeps its messages.

use core::{fmt, mem, pin::pin, task::Poll, time::Duration};
use std::{
	collections::{BTreeSet, VecDeque},
	sync::{
		Arc, Mutex, MutexGuard,
		atomic::{AtomicUsize, Ordering},
	},
};

use futures::{
	StreamExt,
	channel::mpsc,
	future::{self, BoxFuture, Either},
};
use tokio::sync::watch;
use tracing::warn;
use truapi::{
	CallError, CancellationToken, ProductId,
	latest::{
		ChatFeedUpdate, ChatMessage, ChatMessageBody, ChatPageAnchor, ChatReactionDetail,
		ChatUserAction, ProductChatMessagesQueryRequest, ProductChatQueryError,
		ProductChatReactionsQueryRequest, ProductChatUserActionError, ProductChatUserActionRequest,
		ProductChatUserActionResponse,
	},
};

use super::{
	NewerStep, ProductRoomActionAnswer, ProductRoomEvent, ProductRoomHub, ProductRoomKey,
	ProductRoomLink, ProductRoomPageAnswer, ProductRoomReactionsAnswer, ProductRoomWindow,
	SeenMark, WindowLimits, WindowMessage, WindowUndo,
};
use crate::{
	NativeSubscription, Spawner,
	chat_store::{
		ChatStoreError, OperationError, SqliteChatStore, dao,
		outbox::{self, WindowInput},
	},
	host_internal::chat_store::UserActionStore,
	host_logic::chat_rooms::{
		ChatOutboxEntry, ChatOutboxShown, ChatOutboxStatus, ChatUserActionVerdict,
		chat_outbox_view, chat_product_room_action_verdict,
	},
	runtime::WorkerHold,
	time::{Backoff, RealTimer, Timer},
	unix_time::current_unix_millis,
};

const FAILED_PAGE_PAUSE: Duration = Duration::from_secs(1);

const SEEN_ATTEMPTS: usize = 3;
const SEEN_PAUSE: Duration = Duration::from_secs(3);

/// What the open screen of a product room shows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NativeProductRoomWindow {
	/// The messages, oldest first.
	pub messages: Vec<NativeProductRoomMessage>,
	/// The older end of the window.
	pub older: NativeProductRoomEdge,
	/// The newer end of the window: `End` when it shows the newest messages.
	pub newer: NativeProductRoomEdge,
	/// Whether the product answers for the room.
	pub readiness: NativeProductRoomReadiness,
}

/// One message of an open product room.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NativeProductRoomMessage {
	/// The message, as the product gave it and its later updates changed it.
	pub message: ChatMessage,
	/// A message of another participant the user has not seen.
	pub unread: bool,
	/// A message of the user the product does not have yet, which the window
	/// shows from the outbox of the signed-in account: on its way, or failed
	/// and what the user can do about it. `None` for a message of the
	/// product's pages.
	#[uniffi(default)]
	pub outbox: Option<ChatOutboxStatus>,
}

/// One end of the window of an open product room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NativeProductRoomEdge {
	/// A page for this end is on its way.
	Loading,
	/// The product has more messages past this end.
	More,
	/// The room has no message past this end.
	End,
	/// The last page for this end failed. The screen asks it again when the
	/// user scrolls there.
	Failed,
}

/// Whether the product of an open room answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NativeProductRoomReadiness {
	/// The newest page is on its way. The window shows what the host kept of
	/// the room, if anything.
	Loading,
	/// The product gave the newest page.
	Ready,
	/// The product does not answer, for example because its Worker cannot
	/// start. The window keeps what it shows.
	Unavailable,
}

/// How one request for a page of an open product room ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NativeProductRoomPage {
	/// The window took this many new messages.
	Added {
		/// How many.
		count: u32,
	},
	/// The room has no message past this end.
	End,
	/// Another caller is loading this end, or the window has closed.
	Busy,
	/// The product did not give the page.
	Failed,
	/// The product does not answer.
	Unavailable,
}

/// How one action of the user in an open product room ended.
#[derive(Clone, PartialEq, Eq, uniffi::Enum)]
pub enum NativeProductRoomActionOutcome {
	/// The outbox kept the action or the product took it. This is not a
	/// delivery receipt. Follow the window for status changes.
	Done,
	/// The product did not take the action, or never received it. The
	/// window shows what it showed before the action.
	Refused {
		/// The reason the product gave, for the user to read, cut to a
		/// length a notice holds. It can quote what the user wrote: show it,
		/// never log it.
		reason: Option<String>,
	},
	/// The product no longer has the quoted message. Keep the unsent text.
	QuoteUnavailable,
	/// The host cannot tell whether the product took the action. Nothing
	/// sends it again; the product's next feed update shows what it did.
	Unknown,
}

impl fmt::Debug for NativeProductRoomActionOutcome {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::Done => formatter.write_str("Done"),
			Self::QuoteUnavailable => formatter.write_str("QuoteUnavailable"),
			Self::Refused { reason } => formatter
				.debug_struct("Refused")
				.field("reason", &reason.as_ref().map(|_| ".."))
				.finish(),
			Self::Unknown => formatter.write_str("Unknown"),
		}
	}
}

/// Who reacted to one message of an open product room.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum NativeProductRoomReactions {
	/// One entry for each participant and emoji, as the product gave them.
	Reactions {
		/// The reactions.
		reactions: Vec<ChatReactionDetail>,
	},
	/// The room does not declare `reactionDetails`, or the product cannot
	/// tell.
	NotAvailable,
	/// The product did not answer.
	Failed,
}

impl NativeProductRoomReactions {
	fn from_answer(room_id: &str, answer: ProductRoomReactionsAnswer) -> Self {
		match answer {
			Ok(answer) => Self::Reactions { reactions: answer.reactions },
			Err(CallError::Domain(_)) => Self::NotAvailable,
			Err(error) => {
				warn!(%room_id, error = ?error, "the product did not say who reacted");
				Self::Failed
			},
		}
	}
}

impl SqliteChatStore {
	/// Ask a ready Worker who reacted in either kind of room.
	///
	/// The query belongs to the current owner and signed-in session. It is
	/// unavailable without either, or if the room did not request details.
	pub fn query_reactions(
		&self,
		product_id: &ProductId,
		request: ProductChatReactionsQueryRequest,
	) -> BoxFuture<'static, NativeProductRoomReactions> {
		let hub = self.product_rooms();
		let (Some(link), Some((binding, session))) = (hub.link(), outbox::query_lifetime(self))
		else {
			return Box::pin(future::ready(NativeProductRoomReactions::NotAvailable));
		};
		let room_id = request.room_id.clone();
		let mut query = link.reactions(product_id, request);
		Box::pin(async move {
			let current = || {
				!session.is_cancelled() &&
					!hub.ended() && binding.upgrade().is_some_and(|binding| binding.is_current())
			};
			let guarded = future::poll_fn(|cx| {
				if !current() {
					return Poll::Ready(Err(CallError::Unsupported));
				}
				query.as_mut().poll(cx)
			});
			match future::select(pin!(hub.wait_for_end()), guarded).await {
				Either::Right((answer, _))
					if current() && !matches!(answer, Err(CallError::Unsupported)) =>
				{
					NativeProductRoomReactions::from_answer(&room_id, answer)
				},
				_ => NativeProductRoomReactions::NotAvailable,
			}
		})
	}
}

/// Hears what the open screen of a product room shows.
#[uniffi::export(foreign)]
pub trait NativeProductRoomObserver: Send + Sync {
	/// The window changed. Only the latest window arrives after a burst.
	fn on_window(&self, window: NativeProductRoomWindow);
	/// The room no longer keeps its messages in the product, or is gone.
	/// Nothing arrives after this: read the room again.
	fn on_closed(&self);
}

/// The open screen of one room whose product keeps its messages. Close it
/// with `close_room` when the screen goes; dropping it closes it too.
#[derive(uniffi::Object)]
pub struct NativeProductRoom {
	session: Arc<ProductRoomSession>,
	observations: Mutex<Vec<Arc<NativeSubscription>>>,
}

/// Open the screen of `key` in `store`, show `observer` its window, and ask
/// the product for the newest page.
///
/// Fails with `UnknownRoom` for a room the product does not host,
/// `HostStoredRoom` for a room whose messages the host stores, and
/// `NotConfigured` when no runtime reaches the products of the store.
pub async fn open_product_room(
	store: &SqliteChatStore,
	key: ProductRoomKey,
	observer: Arc<dyn NativeProductRoomObserver>,
) -> Result<Arc<NativeProductRoom>, ChatStoreError> {
	open_product_room_with_timer(store, key, observer, Arc::new(RealTimer)).await
}

/// Open a product room with a clock for page and read receipt recovery.
///
/// Uses the same room and session checks as [`open_product_room`].
pub async fn open_product_room_with_timer(
	store: &SqliteChatStore,
	key: ProductRoomKey,
	observer: Arc<dyn NativeProductRoomObserver>,
	timer: Arc<dyn Timer>,
) -> Result<Arc<NativeProductRoom>, ChatStoreError> {
	let hub = store.product_rooms();
	let link = hub.link().ok_or(OperationError::RouteExpired)?;
	let order = store.user_action_order.lock().await;
	let declaration = store.product_declaration(&key.product_id, &key.room_id);
	let pending_deletes = Arc::new(AtomicUsize::default());
	let events = hub.open(key.clone(), pending_deletes.clone());
	let generation = product_room_generation(store, &key).await?;
	if hub.ended() {
		return Err(OperationError::RouteExpired.into());
	}
	let spawner = Spawner::shared_native().map_err(OperationError::Executor)?;
	let window = match hub.kept(&key, generation) {
		Some(entry) => ProductRoomWindow::restored(WindowLimits::SCREEN, entry),
		None => ProductRoomWindow::new(WindowLimits::SCREEN),
	};
	drop(order);
	let hold = link.hold_worker(&key.product_id);
	let state = SessionState::new(generation, declaration, window, hold);
	let account = store.signed_in_account();
	let (shown, shown_receiver) =
		watch::channel(Ok(ShownWindow { account, window: state.snapshot(account) }));
	let session = Arc::new(ProductRoomSession {
		key,
		store: store.clone(),
		hub: hub.clone(),
		link,
		timer,
		pending_deletes,
		spawner: spawner.clone(),
		shown,
		state: Mutex::new(state),
	});
	let delivery = spawner.spawn_observation(deliver(store.clone(), shown_receiver, observer, hub));
	session.spawn_first_page(0);
	let feed = spawner.spawn_observation(Arc::clone(&session).follow(events));
	let outbox = spawner.spawn_observation(Arc::clone(&session).follow_outbox());
	Ok(Arc::new(NativeProductRoom {
		session,
		observations: Mutex::new(vec![delivery, feed, outbox]),
	}))
}

#[uniffi::export]
impl NativeProductRoom {
	/// Whether this room was deleted or the runtime or signing session ended.
	/// A retired screen must not reopen a room for the next owner.
	pub fn owner_changed(&self) -> bool {
		self.session.hub.ended() || matches!(&*self.session.shown.borrow(), Err(ClosedBy::Deleted))
	}

	/// Ask the product for the page before the window.
	pub async fn load_older(&self) -> NativeProductRoomPage {
		self.session.load_older().await
	}

	/// Ask the product for the pages after the window.
	pub async fn load_newer(&self) -> NativeProductRoomPage {
		self.session.load_newer().await
	}

	/// Page until the window holds `message_id`, such as the message a
	/// reply quotes. Answers whether it does.
	pub async fn jump_to(&self, message_id: String) -> bool {
		self.session.jump_to(&message_id).await
	}

	/// Ask the product for the newest page again, as when the room opened.
	pub fn reload(&self) {
		let epoch = self.session.lock().epoch;
		self.session.spawn_first_page(epoch);
	}

	/// Send a text the user wrote, as a reply to `reply_to` when given. The
	/// window shows the pending message at the newest end while it goes.
	pub async fn send_text(
		&self,
		text: String,
		reply_to: Option<String>,
	) -> NativeProductRoomActionOutcome {
		self.session.send_text(text, reply_to).await
	}

	/// Replace the text of a message of the user. The window shows the edit
	/// at once and undoes it when the product refuses it.
	pub async fn edit(&self, message_id: String, text: String) -> NativeProductRoomActionOutcome {
		self.session.edit(&message_id, text).await
	}

	/// Place the user's reaction `emoji` on a message, or remove it when the
	/// user has it. The window shows the change at once and undoes it when
	/// the product refuses it.
	pub async fn toggle_reaction(
		&self,
		message_id: String,
		emoji: String,
	) -> NativeProductRoomActionOutcome {
		self.session.toggle_reaction(&message_id, emoji).await
	}

	/// Delete a message. The window removes it once the product took the
	/// delete.
	pub async fn delete(&self, message_id: String) -> NativeProductRoomActionOutcome {
		self.session.delete(&message_id).await
	}

	/// Ask the product who reacted to a message. Only a room that declares
	/// `reactionDetails` asks the product.
	pub async fn reactions(&self, message_id: String) -> NativeProductRoomReactions {
		self.session.reactions(message_id).await
	}

	/// The user saw `message_ids` on the screen. The host tells the product
	/// the newest of them with a `Seen`, one at a time, when that is news.
	pub fn mark_seen(&self, message_ids: Vec<String>) {
		Arc::clone(&self.session).mark_seen(&message_ids);
	}

	/// The screen closed: keep the newest page for the next open, release
	/// the product's Worker, and stop the observer. Not named `close`, which
	/// the Kotlin bindings give every object to free it.
	pub fn close_room(&self) {
		let observations: Vec<Arc<NativeSubscription>> = self
			.observations
			.lock()
			.expect("product room observations mutex poisoned")
			.drain(..)
			.collect();
		for observation in observations {
			observation.cancel();
		}
		self.session.close(ClosedBy::Screen);
	}
}

impl Drop for NativeProductRoom {
	fn drop(&mut self) {
		self.close_room();
	}
}

/// The configuration generation of `key`, when the product keeps its
/// messages.
async fn product_room_generation(
	store: &SqliteChatStore,
	key: &ProductRoomKey,
) -> Result<u32, ChatStoreError> {
	// Open and restart already hold the write order. Reading a room preview
	// would take that same lock to filter pending actions.
	let key = key.clone();
	store
		.read(move |conn| {
			let room = dao::load_room(conn, &key.product_id, &key.room_id)?
				.ok_or(ChatStoreError::UnknownRoom)?;
			if !dao::room_config(&room).product_source {
				return Err(ChatStoreError::HostStoredRoom);
			}
			Ok(room.config_generation)
		})
		.await
}

#[derive(Clone, PartialEq)]
struct ShownWindow {
	account: Option<[u8; 32]>,
	window: NativeProductRoomWindow,
}

#[derive(PartialEq)]
struct RoomOutbox {
	account: [u8; 32],
	entries: Vec<ChatOutboxEntry>,
}

#[derive(Clone, PartialEq)]
enum ClosedBy {
	Screen,
	SourceChange,
	Deleted,
	OwnerChange,
}

/// Hand `observer` the latest window until the session goes.
async fn deliver(
	store: SqliteChatStore,
	mut shown: watch::Receiver<Result<ShownWindow, ClosedBy>>,
	observer: Arc<dyn NativeProductRoomObserver>,
	hub: Arc<ProductRoomHub>,
) {
	loop {
		let window = shown.borrow_and_update().clone();
		match window {
			Ok(shown) => {
				if shown.account == store.signed_in_account() && !hub.ended() {
					observer.on_window(shown.window);
				}
			},
			Err(ClosedBy::Screen) => return,
			Err(cause) => {
				if cause == ClosedBy::Deleted || hub.ended() {
					observer.on_window(NativeProductRoomWindow {
						messages: Vec::new(),
						older: NativeProductRoomEdge::End,
						newer: NativeProductRoomEdge::End,
						readiness: NativeProductRoomReadiness::Unavailable,
					});
				}
				observer.on_closed();
				return;
			},
		}
		if shown.changed().await.is_err() {
			return;
		}
	}
}

struct ProductRoomSession {
	key: ProductRoomKey,
	store: SqliteChatStore,
	hub: Arc<ProductRoomHub>,
	link: Arc<dyn ProductRoomLink>,
	timer: Arc<dyn Timer>,
	pending_deletes: Arc<AtomicUsize>,
	spawner: Spawner,
	shown: watch::Sender<Result<ShownWindow, ClosedBy>>,
	state: Mutex<SessionState>,
}

/// A cancelled native future must release its reservation in a window
/// that can still be open on another screen.
struct PendingRequest<'room> {
	room: &'room ProductRoomSession,
	epoch: u64,
	operation: Option<Operation>,
}

enum Operation {
	Change(WindowUndo),
	Older(Edge),
	Newer(Edge),
}

impl Drop for PendingRequest<'_> {
	fn drop(&mut self) {
		if let Some(operation) = self.operation.take() {
			self.room.update(self.epoch, |state| match operation {
				Operation::Change(undo) => state.window.undo(undo),
				Operation::Older(previous) => {
					state.window.older_page_failed();
					state.older = previous;
				},
				Operation::Newer(previous) => {
					state.window.newer_run_failed();
					state.newer = previous;
				},
			});
		}
	}
}

/// What a page request for one end of the window does next.
enum EdgeStep {
	/// Ask the next page of the run.
	AskAgain,
	/// The window moved this end while the page loaded: ask this end again.
	Restart,
	/// The request ended.
	Done(NativeProductRoomPage),
}

struct SessionState {
	declaration: Arc<CancellationToken>,
	/// The configuration generation of the room when the window started.
	generation: u32,
	/// Moves on each time the window starts again. An answer to an earlier
	/// epoch belongs to a window that is gone, so it changes nothing.
	epoch: u64,
	/// End pending page queries and read receipts when this window closes or restarts.
	pages: CancellationToken,
	window: ProductRoomWindow,
	readiness: NativeProductRoomReadiness,
	older: Edge,
	newer: Edge,
	/// The next `Seen` to send, and whether one is on its way.
	seen_next: Option<SeenMark>,
	seen_sending: bool,
	/// The outbox of the room for the signed-in account, oldest first.
	outbox: Option<RoomOutbox>,
	hold: Option<WorkerHold>,
	closed: bool,
}

/// What a page request for one end of the window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
	Idle,
	Loading,
	/// The next request waits until this instant on the session clock.
	Failed {
		retry_at: Duration,
	},
}

impl Edge {
	fn reserve(&mut self) -> Option<Self> {
		(*self != Self::Loading).then(|| mem::replace(self, Self::Loading))
	}

	fn pause(self, now: Duration) -> Duration {
		match self {
			Self::Failed { retry_at } => retry_at.saturating_sub(now),
			Self::Idle | Self::Loading => Duration::ZERO,
		}
	}
}

impl SessionState {
	fn new(
		generation: u32,
		declaration: Arc<CancellationToken>,
		window: ProductRoomWindow,
		hold: Option<WorkerHold>,
	) -> Self {
		Self {
			generation,
			declaration,
			epoch: 0,
			pages: CancellationToken::default(),
			window,
			readiness: NativeProductRoomReadiness::Loading,
			older: Edge::Idle,
			newer: Edge::Idle,
			seen_next: None,
			seen_sending: false,
			outbox: None,
			hold,
			closed: false,
		}
	}

	/// What a failed page means for the room: a product that does not answer
	/// makes the room unavailable.
	fn page_failed(&mut self, error: &CallError<ProductChatQueryError>) -> NativeProductRoomPage {
		match error {
			CallError::Domain(_) | CallError::MalformedFrame { .. } => {
				NativeProductRoomPage::Failed
			},
			CallError::Denied |
			CallError::Unsupported |
			CallError::Cancelled |
			CallError::HostFailure { .. } => {
				// An edge failure cannot finish a concurrent newest-page query.
				if self.readiness != NativeProductRoomReadiness::Loading {
					self.readiness = NativeProductRoomReadiness::Unavailable;
				}
				NativeProductRoomPage::Unavailable
			},
		}
	}

	fn snapshot(&self, account: Option<[u8; 32]>) -> NativeProductRoomWindow {
		let entries = match &self.outbox {
			Some(outbox) if Some(outbox.account) == account => outbox.entries.as_slice(),
			_ => &[],
		};
		let window = self.window.messages();
		let unread: BTreeSet<String> = window
			.iter()
			.filter(|shown| shown.unread)
			.map(|shown| shown.message.message_id.clone())
			.collect();
		let messages: Vec<NativeProductRoomMessage> = chat_outbox_view(
			window.into_iter().map(|WindowMessage { message, .. }| message).collect(),
			entries,
			self.window.is_at_newest_end(),
		)
		.into_iter()
		.map(|ChatOutboxShown { message, outbox }| NativeProductRoomMessage {
			unread: unread.contains(&message.message_id),
			message,
			outbox,
		})
		.collect();
		let waits_for_first_page =
			!self.window.has_first_page() && self.readiness == NativeProductRoomReadiness::Loading;
		let older = match self.older {
			Edge::Loading => NativeProductRoomEdge::Loading,
			Edge::Failed { .. } => NativeProductRoomEdge::Failed,
			Edge::Idle if waits_for_first_page => NativeProductRoomEdge::Loading,
			Edge::Idle if self.window.older_anchor().is_some() => NativeProductRoomEdge::More,
			Edge::Idle => NativeProductRoomEdge::End,
		};
		let newer = match self.newer {
			Edge::Loading => NativeProductRoomEdge::Loading,
			Edge::Failed { .. } => NativeProductRoomEdge::Failed,
			Edge::Idle if self.window.is_at_newest_end() => NativeProductRoomEdge::End,
			Edge::Idle => NativeProductRoomEdge::More,
		};
		NativeProductRoomWindow { messages, older, newer, readiness: self.readiness }
	}
}

impl ProductRoomSession {
	fn lock(&self) -> MutexGuard<'_, SessionState> {
		self.state.lock().expect("product room session mutex poisoned")
	}

	/// Show the window of `state`, and keep its newest page for the next
	/// open.
	fn emit(&self, state: &SessionState) {
		if let Some(entry) = state.window.cache_entry() {
			self.hub.keep(self.key.clone(), state.generation, entry, &self.pending_deletes);
		}
		let account = self.store.signed_in_account();
		let window = ShownWindow { account, window: state.snapshot(account) };
		// A change the screen cannot see, such as a seen mark that is no news,
		// does not draw the window again.
		self.shown.send_if_modified(|shown| {
			if shown.as_ref() == Ok(&window) {
				return false;
			}
			*shown = Ok(window);
			true
		});
	}

	/// Change the state of window `epoch` and show it. `None` when that
	/// window is gone.
	fn update<T>(&self, epoch: u64, change: impl FnOnce(&mut SessionState) -> T) -> Option<T> {
		let mut state = self.lock();
		if state.epoch != epoch ||
			state.closed ||
			state.declaration.is_cancelled() ||
			self.hub.ended()
		{
			return None;
		}
		let changed = change(&mut state);
		self.emit(&state);
		Some(changed)
	}

	async fn while_open<T>(&self, epoch: u64, operation: impl Future<Output = T>) -> Option<T> {
		let cancelled = {
			let state = self.lock();
			if state.closed ||
				state.epoch != epoch ||
				state.declaration.is_cancelled() ||
				self.hub.ended()
			{
				return None;
			}
			state.pages.cancelled()
		};
		match future::select(cancelled, pin!(operation)).await {
			Either::Left(_) => None,
			Either::Right((answer, _)) => Some(answer),
		}
	}

	/// Ask the page `anchor`, retrying transient failures. `retrying` tells
	/// the window before each retry, whose answer holds the changes so far.
	async fn query_page(
		&self,
		epoch: u64,
		anchor: ChatPageAnchor,
		mut retrying: impl FnMut(&mut ProductRoomWindow),
	) -> ProductRoomPageAnswer {
		let mut retries = match anchor {
			ChatPageAnchor::Before { cursor: None } => 2,
			_ => 1,
		};
		let mut backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(2));
		let request = ProductChatMessagesQueryRequest {
			room_id: self.key.room_id.clone(),
			anchor,
			page_size: WindowLimits::SCREEN.page_size,
		};
		loop {
			let page = self
				.request(epoch, || self.link.messages_page(&self.key.product_id, request.clone()));
			let answer = self.while_open(epoch, page).await.ok_or(CallError::Cancelled)?;
			let transient = matches!(
				answer,
				Err(CallError::Unsupported |
					CallError::HostFailure { .. } |
					CallError::Domain(ProductChatQueryError::NotAvailable))
			);
			if retries == 0 || !transient {
				return answer;
			}
			retries -= 1;
			self.while_open(epoch, self.timer.sleep(backoff.next_pause()))
				.await
				.ok_or(CallError::Cancelled)?;
			self.update(epoch, |state| retrying(&mut state.window));
		}
	}

	fn spawn_first_page(self: &Arc<Self>, epoch: u64) {
		let started = self.update(epoch, |state| {
			state.readiness = NativeProductRoomReadiness::Loading;
			state.window.start_first_page()
		});
		if started == Some(true) {
			let session = Arc::clone(self);
			self.spawner.spawn(async move { session.load_first_page(epoch).await });
		}
	}

	async fn load_first_page(&self, epoch: u64) {
		let newest = ChatPageAnchor::Before { cursor: None };
		let answer = self.query_page(epoch, newest, ProductRoomWindow::ask_first_page).await;
		self.update(epoch, |state| match answer {
			Ok(page) => {
				state.readiness = if state.window.take_first_page(page) {
					NativeProductRoomReadiness::Ready
				} else {
					NativeProductRoomReadiness::Unavailable
				};
			},
			Err(error) => {
				state.window.first_page_failed();
				warn!(room_id = %self.key.room_id, error = ?error, "the product gave no newest page");
				state.readiness = NativeProductRoomReadiness::Unavailable;
			},
		});
	}

	async fn load_older(&self) -> NativeProductRoomPage {
		let asked = {
			let mut state = self.lock();
			if state.closed || state.declaration.is_cancelled() || self.hub.ended() {
				return NativeProductRoomPage::Busy;
			}
			if state.window.older_anchor().is_none() {
				return NativeProductRoomPage::End;
			}
			let Some(previous) = state.older.reserve() else {
				return NativeProductRoomPage::Busy;
			};
			self.emit(&state);
			(state.epoch, previous)
		};
		let (epoch, previous) = asked;
		let mut pending =
			PendingRequest { room: self, epoch, operation: Some(Operation::Older(previous)) };
		let pause = previous.pause(self.timer.now());
		if self.while_open(epoch, self.timer.sleep(pause)).await.is_none() {
			return NativeProductRoomPage::Failed;
		}
		// A page for an older end the window has moved since would leave a
		// gap, so the request follows the end until a page lands.
		for _ in 0..WindowLimits::SCREEN.page_run_limit {
			let Some(anchor) = self.update(epoch, |state| state.window.start_older_page()) else {
				return NativeProductRoomPage::Failed;
			};
			let Some(anchor) = anchor else {
				pending.operation = None;
				self.update(epoch, |state| state.older = Edge::Idle);
				return NativeProductRoomPage::End;
			};
			let answer =
				self.query_page(epoch, anchor.clone(), ProductRoomWindow::ask_older_page).await;
			let step = self.update(epoch, |state| match answer {
				Ok(page) => {
					let Some(added) = state.window.take_older_page(anchor, page) else {
						return EdgeStep::Restart;
					};
					state.older = Edge::Idle;
					if state.readiness != NativeProductRoomReadiness::Loading {
						state.readiness = NativeProductRoomReadiness::Ready;
					}
					EdgeStep::Done(page_added(added))
				},
				Err(error) => {
					state.window.older_page_failed();
					// The failure belongs to an end the window has left.
					if !state.window.asks_older_end(&anchor) {
						return EdgeStep::Restart;
					}
					state.older = Edge::Failed { retry_at: self.timer.now() + FAILED_PAGE_PAUSE };
					EdgeStep::Done(state.page_failed(&error))
				},
			});
			match step {
				None => return NativeProductRoomPage::Failed,
				Some(EdgeStep::AskAgain | EdgeStep::Restart) => {},
				Some(EdgeStep::Done(outcome)) => {
					pending.operation = None;
					return outcome;
				},
			}
		}
		NativeProductRoomPage::Failed
	}

	async fn load_newer(&self) -> NativeProductRoomPage {
		let asked = {
			let mut state = self.lock();
			if state.closed || state.declaration.is_cancelled() || self.hub.ended() {
				return NativeProductRoomPage::Busy;
			}
			if state.window.is_at_newest_end() {
				return NativeProductRoomPage::End;
			}
			let Some(previous) = state.newer.reserve() else {
				return NativeProductRoomPage::Busy;
			};
			self.emit(&state);
			(state.epoch, previous)
		};
		let (epoch, previous) = asked;
		let mut pending =
			PendingRequest { room: self, epoch, operation: Some(Operation::Newer(previous)) };
		let pause = previous.pause(self.timer.now());
		if self.while_open(epoch, self.timer.sleep(pause)).await.is_none() {
			return NativeProductRoomPage::Failed;
		}
		// A run for a newer end the window has moved since would leave a gap
		// or drop the page that moved it, so the request starts a new run.
		for _ in 0..WindowLimits::SCREEN.page_run_limit {
			let Some(run) = self.update(epoch, |state| state.window.newer_run()) else {
				return NativeProductRoomPage::Failed;
			};
			let Some(mut run) = run else {
				pending.operation = None;
				self.update(epoch, |state| state.newer = Edge::Idle);
				return NativeProductRoomPage::End;
			};
			loop {
				let answer = self
					.query_page(epoch, run.request().clone(), |window| {
						window.ask_newer_page(&mut run)
					})
					.await;
				let step = self.update(epoch, |state| match answer {
					Ok(page) => match state.window.take_newer_page(&mut run, page) {
						NewerStep::AskAgain => EdgeStep::AskAgain,
						NewerStep::Stale => EdgeStep::Restart,
						NewerStep::Added(count) => {
							state.newer = Edge::Idle;
							if state.readiness != NativeProductRoomReadiness::Loading {
								state.readiness = NativeProductRoomReadiness::Ready;
							}
							EdgeStep::Done(page_added(count))
						},
					},
					Err(error) => {
						let current = state.window.continues(&run);
						state.window.newer_run_failed();
						// The failure belongs to an end the window has left.
						if !current {
							return EdgeStep::Restart;
						}
						state.newer =
							Edge::Failed { retry_at: self.timer.now() + FAILED_PAGE_PAUSE };
						EdgeStep::Done(state.page_failed(&error))
					},
				});
				match step {
					None => return NativeProductRoomPage::Failed,
					Some(EdgeStep::AskAgain) => {},
					Some(EdgeStep::Restart) => break,
					Some(EdgeStep::Done(outcome)) => {
						pending.operation = None;
						return outcome;
					},
				}
			}
		}
		NativeProductRoomPage::Failed
	}

	async fn wait_for_first_page(&self) -> bool {
		let mut shown = self.shown.subscribe();
		// The publisher holds the session lock while writing the watch. Never
		// take that lock while borrowing the watch, including in a predicate.
		shown
			.wait_for(|window| {
				!window.as_ref().is_ok_and(|shown| {
					shown.window.readiness == NativeProductRoomReadiness::Loading
				})
			})
			.await
			.is_ok_and(|window| window.is_ok())
	}

	async fn jump_to(&self, message_id: &str) -> bool {
		let Some((epoch, _)) = self.current() else {
			return false;
		};
		if !self.wait_for_first_page().await {
			return false;
		}
		let found = || {
			let state = self.lock();
			(!state.closed &&
				state.epoch == epoch &&
				!state.declaration.is_cancelled() &&
				!self.hub.ended())
			.then(|| state.window.contains(message_id))
		};
		let limit = WindowLimits::SCREEN.page_run_limit;
		for _ in 0..limit {
			if found() != Some(false) {
				break;
			}
			if !matches!(self.load_older().await, NativeProductRoomPage::Added { .. }) {
				break;
			}
		}
		for _ in 0..limit {
			if found() != Some(false) {
				break;
			}
			if !matches!(self.load_newer().await, NativeProductRoomPage::Added { .. }) {
				break;
			}
		}
		found().unwrap_or(false)
	}

	async fn send_text(
		self: &Arc<Self>,
		text: String,
		reply_to: Option<String>,
	) -> NativeProductRoomActionOutcome {
		let Some((epoch, generation)) = self.current() else { return refused_unsent() };
		let missing_quote = reply_to.as_ref().is_some_and(|id| {
			let state = self.lock();
			state.readiness == NativeProductRoomReadiness::Ready &&
				state.window.older_anchor().is_none() &&
				state.window.is_at_newest_end() &&
				!state.window.contains(id)
		});
		let input =
			WindowInput::Message { text: text.clone(), reply_to: reply_to.clone(), missing_quote };
		match self.queue_input(epoch, generation, input).await {
			Ok(true) => {
				if !self.lock().window.is_at_newest_end() {
					self.spawn_first_page(epoch);
				}
				return NativeProductRoomActionOutcome::Done;
			},
			Err(ChatStoreError::UnknownMessage) => {
				return NativeProductRoomActionOutcome::QuoteUnavailable;
			},
			Err(_) => return refused_unsent(),
			Ok(false) => {},
		}
		let reply = reply_to.is_some();
		let action = ChatUserAction::NewMessage {
			body: ChatMessageBody::Text { text },
			reply_to,
			message_id: Some(dao::new_message_id()),
			timestamp: Some(current_unix_millis()),
		};
		// The window adds a new message only at the newest end, whether the
		// product created it or its feed brings it.
		let at_newest_end = self.lock().window.is_at_newest_end();
		if !at_newest_end {
			self.spawn_first_page(epoch);
			if !self.wait_for_first_page().await || !self.lock().window.is_at_newest_end() {
				return refused_unsent();
			}
		}
		let answer = self.send(epoch, generation, action).await;
		if self.current() != Some((epoch, generation)) {
			return match chat_product_room_action_verdict(answer) {
				ChatUserActionVerdict::Refused { .. } => refused_unsent(),
				ChatUserActionVerdict::Accepted => NativeProductRoomActionOutcome::Done,
				ChatUserActionVerdict::Unknown { .. } => NativeProductRoomActionOutcome::Unknown,
			};
		}
		if reply &&
			matches!(answer, Err(CallError::Domain(ProductChatUserActionError::UnknownMessage)))
		{
			return NativeProductRoomActionOutcome::QuoteUnavailable;
		}
		if let Ok(ProductChatUserActionResponse::MessageCreated(message)) = &answer {
			let message = message.clone();
			self.update(epoch, |state| state.window.insert_live(message));
		}
		self.outcome("message", answer)
	}

	async fn queue_input(
		&self,
		epoch: u64,
		generation: u32,
		input: WindowInput,
	) -> Result<bool, ChatStoreError> {
		let _order = self.store.user_action_order.lock().await;
		if self.current() != Some((epoch, generation)) {
			return Err(OperationError::RouteExpired.into());
		}
		let closed = self.lock().pages.clone();
		input
			.queue(&self.store, self.key.clone(), generation, self.hub.clone(), closed)
			.await
	}

	async fn edit(&self, message_id: &str, text: String) -> NativeProductRoomActionOutcome {
		let Some((epoch, generation)) = self.current() else { return refused_unsent() };
		match self
			.queue_input(epoch, generation, WindowInput::Edit(message_id.to_owned(), text.clone()))
			.await
		{
			Ok(true) => return NativeProductRoomActionOutcome::Done,
			Err(_) => return refused_unsent(),
			Ok(false) => {},
		}
		let begun =
			self.begin(epoch, |window| window.begin_edit(message_id, text, current_unix_millis()));
		self.ask_undoable("edit", begun).await
	}

	async fn toggle_reaction(
		&self,
		message_id: &str,
		emoji: String,
	) -> NativeProductRoomActionOutcome {
		let Some((epoch, generation)) = self.current() else { return refused_unsent() };
		match self
			.queue_input(
				epoch,
				generation,
				WindowInput::Toggle(message_id.to_owned(), emoji.clone()),
			)
			.await
		{
			Ok(true) => return NativeProductRoomActionOutcome::Done,
			Err(_) => return refused_unsent(),
			Ok(false) => {},
		}
		let begun = self.begin(epoch, |window| window.begin_reaction(message_id, emoji));
		self.ask_undoable("reaction", begun).await
	}

	async fn reactions(&self, message_id: String) -> NativeProductRoomReactions {
		let Some(current) = self.current() else {
			return NativeProductRoomReactions::NotAvailable;
		};
		let request =
			ProductChatReactionsQueryRequest { room_id: self.key.room_id.clone(), message_id };
		let answer = self
			.request(current.0, || self.link.reactions(&self.key.product_id, request))
			.await;
		if self.current() != Some(current) {
			return NativeProductRoomReactions::NotAvailable;
		}
		NativeProductRoomReactions::from_answer(&self.key.room_id, answer)
	}

	async fn delete(&self, message_id: &str) -> NativeProductRoomActionOutcome {
		let Some((epoch, generation)) = self.current() else {
			return refused_unsent();
		};
		if !self.lock().window.contains(message_id) {
			return refused_unsent();
		}
		let action = ChatUserAction::DeleteMessage { message_id: message_id.to_owned() };
		let answer = self.send(epoch, generation, action).await;
		let outcome = self.outcome("delete", answer);
		if outcome == NativeProductRoomActionOutcome::Done {
			self.update(epoch, |state| state.window.remove(message_id));
		}
		outcome
	}

	/// Start an action the window shows at once. `None` when the window does
	/// not hold its message or is gone.
	fn begin(
		&self,
		epoch: u64,
		change: impl FnOnce(&mut ProductRoomWindow) -> Option<(ChatUserAction, WindowUndo)>,
	) -> Option<Begun> {
		let mut state = self.lock();
		if state.epoch != epoch ||
			state.closed ||
			state.declaration.is_cancelled() ||
			self.hub.ended()
		{
			return None;
		}
		let (action, undo) = change(&mut state.window)?;
		self.emit(&state);
		Some(Begun { epoch, generation: state.generation, action, undo })
	}

	async fn ask_undoable(
		&self,
		kind: &'static str,
		begun: Option<Begun>,
	) -> NativeProductRoomActionOutcome {
		let Some(Begun { epoch, generation, action, undo }) = begun else {
			return refused_unsent();
		};
		let mut pending =
			PendingRequest { room: self, epoch, operation: Some(Operation::Change(undo)) };
		let answer = self.send(epoch, generation, action).await;
		let outcome = self.outcome(kind, answer);
		if !matches!(outcome, NativeProductRoomActionOutcome::Refused { .. }) {
			pending.operation = None;
			self.update(epoch, |state| state.window.accept(undo));
		}
		outcome
	}

	fn mark_seen(self: Arc<Self>, message_ids: &[String]) {
		let start = {
			let mut state = self.lock();
			if state.closed || state.declaration.is_cancelled() || self.hub.ended() {
				return;
			}
			let mark = state.window.mark_seen(message_ids);
			self.emit(&state);
			let Some(mark) = mark else {
				return;
			};
			state.seen_next = Some(mark);
			let start = !state.seen_sending;
			state.seen_sending = true;
			start.then_some((state.epoch, state.generation))
		};
		if let Some((epoch, generation)) = start {
			let session = Arc::clone(&self);
			self.spawner.spawn(async move { session.report_seen(epoch, generation).await });
		}
	}

	/// A newer mark supersedes a failed receipt. Retry only while this window
	/// is open, never more than three attempts for one mark.
	async fn report_seen(&self, epoch: u64, generation: u32) {
		let mut failed = None;
		loop {
			let next = self.update(epoch, |state| {
				// A mark the user made while the last one was on its way can be
				// no news once the product took that one.
				let next = state.seen_next.take().filter(|mark| state.window.is_news(mark));
				state.seen_sending = next.is_some();
				next
			});
			let Some(Some(mark)) = next else {
				return;
			};
			let action = ChatUserAction::Seen { message_id: mark.message_id.clone() };
			let Some(answer) = self.while_open(epoch, self.send(epoch, generation, action)).await
			else {
				return;
			};
			let verdict = self.verdict("seen", answer);
			let Some(retry) = self.update(epoch, |state| {
				if matches!(verdict, ChatUserActionVerdict::Accepted) {
					state.window.seen_reported(mark);
					failed = None;
					return false;
				}
				if state.seen_next.as_ref().is_some_and(|next| *next != mark) {
					return false;
				}
				let failures = match failed.take() {
					Some((previous, count)) if previous == mark => count + 1,
					_ => 1,
				};
				failed = Some((mark.clone(), failures));
				state.seen_next = (failures < SEEN_ATTEMPTS).then_some(mark);
				state.seen_next.is_some()
			}) else {
				return;
			};
			if retry && self.while_open(epoch, self.timer.sleep(SEEN_PAUSE)).await.is_none() {
				return;
			}
		}
	}

	fn close(&self, cause: ClosedBy) {
		let (hold, pages) = {
			let mut state = self.lock();
			if state.closed {
				return;
			}
			state.closed = true;
			state.window.first_page_failed();
			state.window.older_page_failed();
			state.window.newer_run_failed();
			(state.hold.take(), state.pages.clone())
		};
		pages.cancel();
		// Releasing the hold can call into the host, so not under the lock.
		drop(hold);
		// Deliver closure in order with the windows and wake pending jumps.
		self.shown.send_modify(|shown| *shown = Err(cause));
	}

	/// The epoch and the configuration generation of an open window.
	fn current(&self) -> Option<(u64, u32)> {
		let state = self.lock();
		(!state.closed && !state.declaration.is_cancelled() && !self.hub.ended())
			.then_some((state.epoch, state.generation))
	}

	/// Capture the route under the same declaration as the screen. The Worker
	/// may not be ready yet, so release the write order before waiting for it.
	async fn request<T, E, F>(
		&self,
		epoch: u64,
		capture: impl FnOnce() -> F,
	) -> Result<T, CallError<E>>
	where
		F: Future<Output = Result<T, CallError<E>>>,
	{
		let request = {
			let _order = self.store.user_action_order.lock().await;
			if self.current().is_none_or(|(current, _)| current != epoch) {
				return Err(CallError::Unsupported);
			}
			capture()
		};
		request.await
	}

	async fn send(
		&self,
		epoch: u64,
		generation: u32,
		action: ChatUserAction,
	) -> ProductRoomActionAnswer {
		let request = ProductChatUserActionRequest { room_id: self.key.room_id.clone(), action };
		self.request(epoch, || self.link.user_action(&self.key.product_id, generation, request))
			.await
	}

	fn verdict(
		&self,
		kind: &'static str,
		answer: ProductRoomActionAnswer,
	) -> ChatUserActionVerdict {
		let verdict = chat_product_room_action_verdict(answer);
		let room_id = &self.key.room_id;
		match &verdict {
			ChatUserActionVerdict::Accepted => {},
			ChatUserActionVerdict::Refused { reason, .. } => {
				warn!(%room_id, kind, %reason, "the product refused a chat user action");
			},
			ChatUserActionVerdict::Unknown { reason } => {
				warn!(%room_id, kind, %reason, "a chat user action has no known outcome");
			},
		}
		verdict
	}

	fn outcome(
		&self,
		kind: &'static str,
		answer: ProductRoomActionAnswer,
	) -> NativeProductRoomActionOutcome {
		match self.verdict(kind, answer) {
			ChatUserActionVerdict::Accepted => NativeProductRoomActionOutcome::Done,
			ChatUserActionVerdict::Refused { product_reason, .. } => {
				NativeProductRoomActionOutcome::Refused {
					reason: product_reason.map(|reason| reason.into_text()),
				}
			},
			ChatUserActionVerdict::Unknown { .. } => NativeProductRoomActionOutcome::Unknown,
		}
	}

	/// Change the window as the room's events say, until the screen closes
	/// or the room no longer keeps its messages in the product.
	async fn follow(self: Arc<Self>, events: mpsc::UnboundedReceiver<ProductRoomEvent>) {
		let retired = core::pin::pin!(self.hub.wait_for_end());
		let feed = core::pin::pin!(self.follow_events(events));
		if matches!(future::select(retired, feed).await, Either::Left(_)) {
			self.close(ClosedBy::OwnerChange);
		}
	}

	async fn follow_events(
		self: &Arc<Self>,
		mut events: mpsc::UnboundedReceiver<ProductRoomEvent>,
	) {
		let mut queued = VecDeque::new();
		loop {
			let event = match queued.pop_front() {
				Some(event) => event,
				None => match events.next().await {
					Some(event) => event,
					None => return,
				},
			};
			match event {
				ProductRoomEvent::Feed(update) => {
					let epoch = self.lock().epoch;
					let deletion = matches!(*update, ChatFeedUpdate::Deleted { .. });
					let applied = self.update(epoch, |state| {
						if deletion {
							self.pending_deletes.fetch_sub(1, Ordering::Release);
						}
						state.window.apply(*update);
					});
					if deletion && applied.is_none() {
						self.pending_deletes.fetch_sub(1, Ordering::Release);
					}
				},
				ProductRoomEvent::Deleted => {
					self.close(ClosedBy::Deleted);
					return;
				},
				ProductRoomEvent::HostStored => {
					self.close(ClosedBy::SourceChange);
					return;
				},
				ProductRoomEvent::Reset => {
					if !self.restart(&mut events, &mut queued).await {
						return;
					}
				},
			}
		}
	}

	/// Re-read the outbox after each commit, including account changes.
	async fn follow_outbox(self: Arc<Self>) {
		let mut commits = self.store.observe_revisions();
		while let Some(commit) = commits.next().await {
			if let Err(error) = commit {
				warn!(?error, "could not observe chat outbox changes");
				continue;
			}
			let entries = match self.store.signed_in_account() {
				Some(account) => {
					match self.store.outbox(&account, &self.key.product_id, &self.key.room_id).await
					{
						Ok(entries) => Some(RoomOutbox { account, entries }),
						Err(error) => {
							warn!(?error, "could not read the product room outbox");
							None
						},
					}
				},
				None => None,
			};
			let mut state = self.lock();
			if state.closed || self.hub.ended() {
				return;
			}
			if state.outbox != entries {
				state.outbox = entries;
				if !state.declaration.is_cancelled() {
					self.emit(&state);
				}
			}
		}
	}

	/// Start the window again after the room changed its configuration.
	/// Answers whether the screen stays open. Moves the events already sent
	/// to `queued`, where the caller handles them next.
	async fn restart(
		self: &Arc<Self>,
		events: &mut mpsc::UnboundedReceiver<ProductRoomEvent>,
		queued: &mut VecDeque<ProductRoomEvent>,
	) -> bool {
		let order = self.store.user_action_order.lock().await;
		// Declarations send their events under the same lock, so the event of
		// every declaration so far is queued. When one of them ends the
		// screen, it decides: the screen never serves the room past it, even
		// when a later declaration moved the messages back to the product.
		while let Ok(event) = events.try_recv() {
			queued.push_back(event);
		}
		if queued
			.iter()
			.any(|event| matches!(event, ProductRoomEvent::HostStored | ProductRoomEvent::Deleted))
		{
			self.pending_deletes.fetch_sub(1, Ordering::Release);
			return true;
		}
		let declaration = self.store.product_declaration(&self.key.product_id, &self.key.room_id);
		let Ok(generation) = product_room_generation(&self.store, &self.key).await else {
			drop(order);
			self.close(ClosedBy::SourceChange);
			return false;
		};
		let (epoch, pages) = {
			let mut state = self.lock();
			if state.closed {
				return false;
			}
			state.epoch += 1;
			self.pending_deletes.fetch_sub(1, Ordering::Release);
			state.declaration = declaration;
			state.generation = generation;
			state.window = ProductRoomWindow::new(WindowLimits::SCREEN);
			state.readiness = NativeProductRoomReadiness::Loading;
			state.older = Edge::Idle;
			state.newer = Edge::Idle;
			state.seen_next = None;
			state.seen_sending = false;
			self.emit(&state);
			(state.epoch, mem::take(&mut state.pages))
		};
		drop(order);
		pages.cancel();
		self.spawn_first_page(epoch);
		true
	}
}

/// An action the window shows already, on its way to the product.
struct Begun {
	epoch: u64,
	generation: u32,
	action: ChatUserAction,
	undo: WindowUndo,
}

fn page_added(count: usize) -> NativeProductRoomPage {
	NativeProductRoomPage::Added { count: u32::try_from(count).unwrap_or(u32::MAX) }
}

/// The outcome of an action that never reached the product.
fn refused_unsent() -> NativeProductRoomActionOutcome {
	NativeProductRoomActionOutcome::Refused { reason: None }
}
