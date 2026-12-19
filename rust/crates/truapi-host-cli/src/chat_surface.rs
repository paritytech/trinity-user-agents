//! Browser page for the chat of a development worker.
//!
//! `truapi-host dev` stands in for the phone a chat product runs beside. It
//! keeps the rooms of the product in a chat store of the core, as a phone
//! does, and the worker of the product connects on [`WORKER_PATH`]. This
//! module serves a page on [`PAGE_PATH`] that draws those rooms and lets a
//! person use them as the user of a phone does.
//!
//! The page speaks a JSON protocol on [`SOCKET_PATH`]. The host sends a
//! snapshot of the rooms and their messages, then what changes in the store.
//! The page sends one operation per thing the person does, and the store
//! applies it as it does on a phone: in a room that the product registered
//! for user actions, the core sends it to the product as a user action;
//! otherwise a new message reaches every live worker as `MessagePosted`
//! through `chat.actionSubscribe()`, with peer `native` as on iOS and Android.
//!
//! A room whose product keeps its messages is opened as a phone opens it: the
//! core's screen of the room asks the product for pages, and the page draws
//! the window the core shows. What the person does there goes to the product
//! through that screen, and the room needs no registration for it.
//!
//! The Worker connects as the core's worker lifecycle tracks it: see
//! [`crate::dev_worker`].
//!
//! When `TRUAPI_CHAT_LOG` names a path, what the store accepts from the core
//! and the messages the user sends from the page are written to it, as the
//! in-memory chat host of `signing-host` and `pairing-host` writes them.

use std::{
	collections::BTreeMap,
	path::{Path, PathBuf},
	sync::{Arc, Mutex},
};

use anyhow::{Context, Result};
use futures::{FutureExt, channel::mpsc, future::BoxFuture};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
	io::{AsyncRead, AsyncWrite},
	sync::watch,
};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};
use truapi::{
	CancellationToken, HostRuntime, ProductRuntimeError, SigningHost, WorkerState,
	chat_store::{
		ChatOutboxSession, ChatStoreError, FailureAction, NativeChatMessage, NativeChatRefusal,
		NativeChatRefusedAction, NativeChatRoom, NativeChatSendRoute, NativeProductRoom,
		NativeProductRoomActionOutcome, NativeProductRoomEdge, NativeProductRoomMessage,
		NativeProductRoomObserver, NativeProductRoomPage, NativeProductRoomReactions,
		NativeProductRoomReadiness, NativeProductRoomWindow, SqliteChatStore,
	},
	host_logic::chat_rooms::{
		ChatListLine, ChatListOrderKey, ChatListRow, ChatListRowFacts, ChatOutboxFailure,
		ChatOutboxStatus, ProductReason, chat_list_order, chat_list_row,
	},
	latest::{
		ChatActionPayload, ChatCallRecord, ChatContactEvent, ChatMediaItem, ChatMediaMeta,
		ChatMessageBody, ChatMessageContent, ChatMessageStatus, ChatPreviewMessage,
		ChatReactionSummary, ChatResource, ChatRoomBadge, ChatRoomConfig, ChatRoomFooter,
		HostChatActionSubscribeItem, ProductChatReactionsQueryRequest,
	},
	platform::{ProductId, chat_room_icon_text},
	store::DbError,
};

use crate::{
	chat_log::{ChatLog, DevChatPlatform},
	dev_worker::DevWorkerEngine,
};

/// Path of the chat page.
pub const PAGE_PATH: &str = "/chat";

/// Path of the WebSocket the page speaks the page protocol on.
pub const SOCKET_PATH: &str = "/chat/ws";

/// Path of the product-frame WebSocket a worker opens.
pub const WORKER_PATH: &str = "/worker";

/// Path of the bridge script that points a page at [`WORKER_PATH`].
pub const WORKER_BOOTSTRAP_PATH: &str = "/worker/bootstrap.js";

/// Path the configured worker bundle is served from.
pub const WORKER_BUNDLE_PATH: &str = "/worker/index.js";

/// Browser URL of the chat page for a frame endpoint that has one. A private
/// Unix socket has no browser-facing address.
pub fn page_url(frame_url: &str) -> Option<String> {
	let authority = frame_url.strip_prefix("ws://")?;
	Some(format!("http://{authority}{PAGE_PATH}"))
}

/// Peer of every action the page sends, as iOS and Android send it.
const PEER: &str = "native";

const PAGE: &str = include_str!("chat_surface.html");

/// Placeholder in [`PAGE`] where the worker's scripts go. It sits after the
/// page's own script, which has to capture `WebSocket` before the bridge
/// script installs the product sandbox over it.
const WORKER_BOOT_MARKER: &str = "<!--WORKER_BOOT-->";

const WORKER_BOOT: &str = "<script src=\"/worker/bootstrap.js\"></script>\n\
     <script type=\"module\" src=\"/worker/index.js\"></script>";

/// The text of a message that has no text of its own.
const SENT_A_MESSAGE: &str = "Sent a message";

type PublishAction =
	dyn Fn(HostChatActionSubscribeItem) -> Result<(), ProductRuntimeError> + Send + Sync;

/// The chat store of one `dev` run. It lives in a private directory that is
/// removed when the store is dropped, so every run starts with no rooms.
pub struct DevChatStore {
	store: Arc<SqliteChatStore>,
	platform: Arc<DevChatPlatform>,
	log: Arc<ChatLog>,
	_directory: tempfile::TempDir,
}

impl DevChatStore {
	/// Create the store in a new private directory. What the store accepts
	/// from the core and from the page is written to `log`, when it names a
	/// path.
	pub async fn open(log: ChatLog) -> Result<Self> {
		let directory = tempfile::Builder::new()
			.prefix("truapi-dev-chat-")
			.tempdir()
			.context("create the directory of the dev chat store")?;
		let store = SqliteChatStore::open(&directory.path().join("chat.sqlite3"))
			.await
			.context("open the dev chat store")?
			.with_reaction_details();
		let log = Arc::new(log);
		let platform = DevChatPlatform::new(log.clone());
		Ok(Self { store: Arc::new(store), platform, log, _directory: directory })
	}

	/// The store, which the page reads and changes, and which takes the user
	/// actions of the core.
	pub fn store(&self) -> &Arc<SqliteChatStore> {
		&self.store
	}

	/// The runtime takes this adapter before it can issue the Worker store.
	pub fn platform(&self) -> Arc<DevChatPlatform> {
		self.platform.clone()
	}
}

/// Keep the runtime that owns the dev chat alive until the frame server stops.
///
/// Dropping the guard also releases a partially installed user-action route.
#[must_use = "dropping the session releases the chat store"]
pub struct DevChatSession {
	host: Arc<HostRuntime<SigningHost>>,
	outbox: Option<Arc<ChatOutboxSession>>,
}

impl Drop for DevChatSession {
	fn drop(&mut self) {
		let serving = self.outbox.is_some();
		drop(self.outbox.take());
		self.host.chat_user_actions().release();
		if serving {
			self.host.workers().shutdown();
		}
	}
}

/// Live worker connections, keyed by attachment order.
#[derive(Default)]
struct Workers {
	next: u64,
	live: BTreeMap<u64, Arc<PublishAction>>,
}

/// The development chat page for one host.
pub struct ChatSurface {
	database: Arc<SqliteChatStore>,
	platform: Arc<DevChatPlatform>,
	/// Where the messages the user sends are written, as the core's are.
	log: Arc<ChatLog>,
	worker_bundle: Option<PathBuf>,
	/// The product whose rooms the page shows and acts on.
	product_id: ProductId,
	/// Ties the page's Worker connections to the core's worker lifecycle.
	engine: Arc<DevWorkerEngine>,
	workers: Mutex<Workers>,
	/// Number of live workers, for every open page.
	connected: watch::Sender<usize>,
}

/// Keeps a worker attached to the page until dropped.
pub struct WorkerAttachment {
	surface: Arc<ChatSurface>,
	id: u64,
}

impl Drop for WorkerAttachment {
	fn drop(&mut self) {
		let mut workers = self.surface.lock_workers();
		workers.live.remove(&self.id);
		self.surface.connected.send_replace(workers.live.len());
	}
}

/// An operation a page sends, tagged on `op`. `reqId` is the page's own
/// number for the operation, which its answer or refusal carries.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum PageOp {
	/// The user sends a text, as a message of the room. `replyTo` is the id
	/// of the message it quotes.
	Post {
		#[serde(default)]
		req_id: u64,
		room_id: String,
		text: String,
		#[serde(default)]
		reply_to: Option<String>,
	},
	/// The user edits the text of a message of their own.
	Edit {
		#[serde(default)]
		req_id: u64,
		room_id: String,
		message_id: String,
		text: String,
	},
	/// The user places or removes a reaction. In a room whose product keeps
	/// its messages, the core's screen toggles the reaction the user has.
	React {
		#[serde(default)]
		req_id: u64,
		room_id: String,
		message_id: String,
		emoji: String,
		placed: bool,
	},
	/// The newest message on screen.
	Seen {
		#[serde(default)]
		req_id: u64,
		room_id: String,
		message_id: String,
	},
	/// The user opened a room. The page shows its refusals from now on, or,
	/// for a room whose product keeps its messages, its window.
	Open { room_id: String },
	/// Retry a send the core gave up on, keeping its message id.
	Retry { req_id: u64, room_id: String, message_id: String },
	/// Send stale text under a new id and the current room terms.
	SendAsNew { req_id: u64, room_id: String, message_id: String },
	/// Remove a failed send from the signed-in account's outbox.
	Discard { req_id: u64, room_id: String, message_id: String },
	/// The page needs the messages before the window of the open room.
	Older {
		#[serde(default)]
		req_id: u64,
		room_id: String,
	},
	/// The page needs the messages after the window of the open room.
	Newer {
		#[serde(default)]
		req_id: u64,
		room_id: String,
	},
	/// The user tapped a reply quote: page until the window holds the
	/// message.
	Jump {
		#[serde(default)]
		req_id: u64,
		room_id: String,
		message_id: String,
	},
	/// Ask the product for the newest page of the open room again.
	Reload {
		#[serde(default)]
		req_id: u64,
		room_id: String,
	},
	/// The user deletes a message of their own.
	Delete {
		#[serde(default)]
		req_id: u64,
		room_id: String,
		message_id: String,
	},
	/// The user asks who reacted to a message.
	Reactions {
		#[serde(default)]
		req_id: u64,
		room_id: String,
		message_id: String,
	},
}

/// The room a page has open.
struct OpenRoom {
	room_id: String,
	ended: BoxFuture<'static, ()>,
	refusals: Refusals,
	product: Option<ProductScreen>,
}

struct ProductScreen {
	room: Arc<NativeProductRoom>,
	events: mpsc::UnboundedReceiver<NativeProductRoomWindow>,
}

impl Drop for ProductScreen {
	/// The screen closes with the page that showed it, even while an action
	/// started on it still waits for the product.
	fn drop(&mut self) {
		self.room.close_room();
	}
}

impl PageOp {
	/// The name its answer carries.
	fn name(&self) -> &'static str {
		match self {
			Self::Post { .. } => "post",
			Self::Edit { .. } => "edit",
			Self::React { .. } => "react",
			Self::Seen { .. } => "seen",
			Self::Open { .. } => "open",
			Self::Retry { .. } => "retry",
			Self::SendAsNew { .. } => "sendAsNew",
			Self::Discard { .. } => "discard",
			Self::Older { .. } => "older",
			Self::Newer { .. } => "newer",
			Self::Jump { .. } => "jump",
			Self::Reload { .. } => "reload",
			Self::Delete { .. } => "delete",
			Self::Reactions { .. } => "reactions",
		}
	}

	/// The page's number for it. `open` has none.
	fn req_id(&self) -> u64 {
		match self {
			Self::Open { .. } => 0,
			Self::Post { req_id, .. } |
			Self::Edit { req_id, .. } |
			Self::React { req_id, .. } |
			Self::Seen { req_id, .. } |
			Self::Retry { req_id, .. } |
			Self::SendAsNew { req_id, .. } |
			Self::Discard { req_id, .. } |
			Self::Older { req_id, .. } |
			Self::Newer { req_id, .. } |
			Self::Jump { req_id, .. } |
			Self::Reload { req_id, .. } |
			Self::Delete { req_id, .. } |
			Self::Reactions { req_id, .. } => *req_id,
		}
	}

	/// The room it is about.
	fn room_id(&self) -> &str {
		match self {
			Self::Post { room_id, .. } |
			Self::Edit { room_id, .. } |
			Self::React { room_id, .. } |
			Self::Seen { room_id, .. } |
			Self::Open { room_id } |
			Self::Retry { room_id, .. } |
			Self::SendAsNew { room_id, .. } |
			Self::Discard { room_id, .. } |
			Self::Older { room_id, .. } |
			Self::Newer { room_id, .. } |
			Self::Jump { room_id, .. } |
			Self::Reload { room_id, .. } |
			Self::Delete { room_id, .. } |
			Self::Reactions { room_id, .. } => room_id,
		}
	}
}

/// Hands what the core's screen of a product room shows to the page
/// connection that opened it.
struct WindowRelay(mpsc::UnboundedSender<NativeProductRoomWindow>);

impl NativeProductRoomObserver for WindowRelay {
	fn on_window(&self, window: NativeProductRoomWindow) {
		let _ = self.0.unbounded_send(window);
	}

	fn on_closed(&self) {
		self.0.close_channel();
	}
}

/// The rooms of the product as the page draws them, in chat list order, and
/// the messages of each room in display order.
struct View {
	rooms: Vec<Value>,
	messages: Vec<(String, Vec<Value>)>,
}

/// What the page was last sent, so it is sent only what changed.
#[derive(Default)]
struct Shown {
	revision: Option<u64>,
	rooms: Vec<Value>,
	/// Room id to the messages of the room by message id.
	messages: BTreeMap<String, BTreeMap<String, Value>>,
}

impl Shown {
	/// Take `view` as the one at `revision`, and answer the frames that bring
	/// a page that drew the view before it up to it.
	fn advance(&mut self, revision: u64, view: View) -> Vec<Value> {
		let mut frames = Vec::new();
		if self.rooms != view.rooms {
			frames.push(json!({ "kind": "rooms", "rooms": view.rooms }));
			self.rooms = view.rooms;
		}
		let mut shown = BTreeMap::new();
		for (room_id, messages) in view.messages {
			let mut before = self.messages.remove(&room_id).unwrap_or_default();
			let mut now = BTreeMap::new();
			for message in messages {
				let message_id = message["messageId"].as_str().unwrap_or_default().to_owned();
				if before.remove(&message_id).as_ref() != Some(&message) {
					frames
						.push(json!({ "kind": "message", "roomId": room_id, "message": message }));
				}
				now.insert(message_id, message);
			}
			for message_id in before.into_keys() {
				frames.push(
					json!({ "kind": "messageDeleted", "roomId": room_id, "messageId": message_id }),
				);
			}
			shown.insert(room_id, now);
		}
		self.messages = shown;
		self.revision = Some(revision);
		frames
	}
}

/// The refusals of the room a page has open.
type Refusals = mpsc::UnboundedReceiver<NativeChatRefusal>;

impl ChatSurface {
	/// Build a page over the rooms of `product_id` in the store of `chat`,
	/// serving the worker bundle at `worker_bundle` when one is configured.
	/// The page shows and acts on no room of another product.
	pub fn new(
		chat: &DevChatStore,
		worker_bundle: Option<PathBuf>,
		product_id: ProductId,
	) -> Arc<Self> {
		Arc::new(Self {
			database: chat.store().clone(),
			platform: chat.platform(),
			log: chat.log.clone(),
			worker_bundle,
			engine: DevWorkerEngine::new(product_id.clone()),
			product_id,
			workers: Mutex::new(Workers::default()),
			connected: watch::channel(0).0,
		})
	}

	/// Bind the chat store and Worker engine to the runtime that serves the page.
	///
	/// Keep the session until the server stops. A second installation on the
	/// same runtime or page fails without releasing the first installation.
	pub fn install(&self, host: &Arc<HostRuntime<SigningHost>>) -> Result<DevChatSession> {
		anyhow::ensure!(self.platform.retired().is_none(), "dev chat is already bound");
		anyhow::ensure!(
			host.install_chat_user_actions(self.database.clone()),
			"host already serves chat"
		);
		let mut session = DevChatSession { host: host.clone(), outbox: None };
		let store =
			host.chat_user_actions().worker_store().context("no store for the dev Worker")?;
		anyhow::ensure!(self.platform.bind(store), "dev chat is already bound");
		anyhow::ensure!(self.engine.install(host), "dev host already has a Worker engine");
		let outbox = host.bind_chat_outbox(&self.database);
		let current = outbox.is_current();
		session.outbox = Some(outbox);
		anyhow::ensure!(current, "dev chat ownership changed during installation");
		Ok(session)
	}

	fn store(&self) -> &SqliteChatStore {
		self.platform.store()
	}

	/// The engine that ties the page's Worker connections to the core.
	pub fn engine(&self) -> &Arc<DevWorkerEngine> {
		&self.engine
	}

	/// The worker bundle the page boots, if one was configured.
	pub fn worker_bundle_path(&self) -> Option<&Path> {
		self.worker_bundle.as_deref()
	}

	/// How many worker connections are attached now.
	#[cfg(test)]
	pub fn connected_workers(&self) -> usize {
		*self.connected.borrow()
	}

	fn lock_workers(&self) -> std::sync::MutexGuard<'_, Workers> {
		self.workers.lock().expect("worker registry lock poisoned")
	}

	/// Deliver the page's actions through `publish` until the returned attachment
	/// is dropped.
	pub fn attach_worker(
		self: &Arc<Self>,
		publish: impl Fn(HostChatActionSubscribeItem) -> Result<(), ProductRuntimeError>
		+ Send
		+ Sync
		+ 'static,
	) -> WorkerAttachment {
		let mut workers = self.lock_workers();
		let id = workers.next;
		workers.next += 1;
		workers.live.insert(id, Arc::new(publish));
		self.connected.send_replace(workers.live.len());
		WorkerAttachment { surface: Arc::clone(self), id }
	}

	/// The page, booting the worker from it only when a bundle is configured.
	pub fn page(&self) -> String {
		let boot = if self.worker_bundle.is_some() { WORKER_BOOT } else { "" };
		PAGE.replacen(WORKER_BOOT_MARKER, boot, 1)
	}

	/// The worker bundle as it is on disk now, or the reason there is none.
	/// Read per request because a watch build rewrites it underneath.
	pub fn worker_bundle(&self) -> Result<String, String> {
		let Some(path) = self.worker_bundle.as_ref() else {
			return Err(format!(
				"no worker bundle is configured; pass `truapi-host dev --worker-bundle <PATH>` to serve one at {WORKER_BUNDLE_PATH}\n"
			));
		};
		std::fs::read_to_string(path).map_err(|error| {
			format!(
				"worker bundle {} cannot be read ({error}); is its build still running?\n",
				path.display()
			)
		})
	}

	/// Ends both the page and its Worker when another host takes the store.
	pub fn retired(&self) -> Result<&CancellationToken> {
		self.platform.retired().context("dev chat not installed")
	}

	/// Serve one page connection: send the snapshot, then every change of the
	/// store, of the workers and of the open room, and apply each operation
	/// the page sends.
	pub async fn serve_ws<S>(self: &Arc<Self>, ws: WebSocketStream<S>) -> Result<()>
	where
		S: AsyncRead + AsyncWrite + Unpin,
	{
		let retired = self.retired()?;
		let session = self.store().product_rooms();
		tokio::select! {
			biased;
			_ = retired.cancelled() => Ok(()),
			_ = session.wait_for_end() => Ok(()),
			result = self.drive_page(ws) => result,
		}
	}

	async fn drive_page<S>(&self, ws: WebSocketStream<S>) -> Result<()>
	where
		S: AsyncRead + AsyncWrite + Unpin,
	{
		let (mut write, mut read) = ws.split();
		let mut connected = self.connected.subscribe();
		let mut worker_states = self.engine.observe();
		let mut revisions = self.store().observe_revisions();
		let Some(revision) = revisions.next().await.transpose()? else {
			return Ok(());
		};
		let view = self.view().await?;
		let workers = *connected.borrow_and_update();
		write.send(frame(&self.snapshot(&view, workers))).await?;
		let mut shown = Shown::default();
		// The snapshot carries the whole view.
		shown.advance(revision, view);
		let mut open: Option<OpenRoom> = None;
		let (later, mut answers) = mpsc::unbounded();
		loop {
			let frames = tokio::select! {
				update = revisions.next() => match update {
					Some(Err(DbError::Closed)) | None => break,
					Some(revision) => self.changes(&mut shown, revision?).await?,
				},
				changed = connected.changed() => {
					if changed.is_err() {
						break;
					}
					vec![json!({ "kind": "workers", "connected": *connected.borrow_and_update() })]
				},
				state = next_worker_state(&mut worker_states) => vec![worker_state_json(&state)],
				event = next_open_event(&mut open) => vec![event],
				Some(answer) = answers.next() => vec![answer],
				message = read.next() => match message {
					Some(Ok(Message::Text(text))) => {
						let Some(reply) = self.apply(&text, &mut open, &later).await else {
							continue;
						};
						// The change first, so the page draws it before it
						// reads the answer.
						let revision = self.store().commit_revision().await?;
						let mut frames = self.changes(&mut shown, revision).await?;
						frames.push(reply);
						frames
					},
					Some(Ok(Message::Close(_)) | Err(_)) | None => break,
					Some(Ok(_)) => continue,
				},
			};
			for reply in &frames {
				write.send(frame(reply)).await?;
			}
		}
		Ok(())
	}

	fn snapshot(&self, view: &View, workers: usize) -> Value {
		let messages: Vec<Value> = view
			.messages
			.iter()
			.flat_map(|(room_id, messages)| {
				messages
					.iter()
					.map(move |message| json!({ "roomId": room_id, "message": message }))
			})
			.collect();
		json!({
			"kind": "snapshot",
			"productId": self.product_id,
			"peer": PEER,
			"worker": { "configured": self.worker_bundle.is_some(), "connected": workers },
			"rooms": view.rooms,
			"messages": messages,
		})
	}

	/// The rooms of the product and their messages, as the store holds them
	/// now.
	async fn view(&self) -> Result<View, ChatStoreError> {
		let rooms = self.store().list_rooms(&self.product_id).await?;
		let rows: Vec<ChatListRow> = rooms
			.iter()
			.map(|room| {
				chat_list_row(ChatListRowFacts {
					stored_config: room.stored_config.clone(),
					stored_preview: room.stored_preview.clone(),
					host_unseen_reaction: room.unseen_reaction,
				})
			})
			.collect();
		let keys = rooms
			.iter()
			.zip(&rows)
			.map(|(room, row)| ChatListOrderKey {
				pinned: row.pinned,
				product_time: row.product_time,
				message_order: room.last_message_order,
				message_time: room.last_message_timestamp,
				tie_break: room.room_id.clone(),
			})
			.collect();
		let mut view = View { rooms: Vec::new(), messages: Vec::new() };
		for index in chat_list_order(keys) {
			let (room, row) = (&rooms[index as usize], &rows[index as usize]);
			view.rooms.push(room_json(room, row));
			if room.config.product_source {
				continue;
			}
			let messages =
				self.store().messages(&self.product_id, &room.room_id, None, None).await?;
			view.messages
				.push((room.room_id.clone(), messages.iter().map(message_json).collect()));
		}
		Ok(view)
	}

	/// What changed in the store since `shown`, as frames for the page.
	async fn changes(
		&self,
		shown: &mut Shown,
		revision: u64,
	) -> Result<Vec<Value>, ChatStoreError> {
		// A page operation can read its commit before the stream delivers it.
		if shown.revision.is_some_and(|seen| revision <= seen) {
			return Ok(Vec::new());
		}
		Ok(shown.advance(revision, self.view().await?))
	}

	/// Apply one page operation, and answer the reply that names its request,
	/// if it answers now. An operation on the core's screen of a room whose
	/// product keeps its messages waits for the product without holding the
	/// page: its answer goes to `later` when it comes, and the window keeps
	/// arriving meanwhile, as on a phone.
	async fn apply(
		&self,
		text: &str,
		open: &mut Option<OpenRoom>,
		later: &mpsc::UnboundedSender<Value>,
	) -> Option<Value> {
		let op = match serde_json::from_str::<PageOp>(text) {
			Ok(op) => op,
			Err(error) => return Some(error_reply(None, format!("malformed op: {error}"))),
		};
		if let PageOp::Open { room_id } = op {
			// The screen of the room open before closes first, as a phone
			// shows one room at a time.
			*open = None;
			return match self.open_room(room_id.clone()).await {
				Ok(room) => {
					*open = Some(room);
					None
				},
				Err(reason) => {
					Some(json!({ "kind": "error", "roomId": room_id, "message": reason }))
				},
			};
		}
		let req_id = op.req_id();
		let Some(OpenRoom { room_id, ended, product, .. }) = open else {
			return Some(error_reply(Some(req_id), "room is not open".to_owned()));
		};
		if room_id.as_str() != op.room_id() {
			return Some(error_reply(Some(req_id), "room is no longer open".to_owned()));
		}
		if product.is_none() &&
			let PageOp::Post { room_id, text, reply_to, .. } = op
		{
			let quoted = tokio::select! {
				biased;
				_ = ended => return Some(close_screen(open)),
				quoted = self.quote(&room_id, reply_to.as_deref()) => quoted,
			};
			// Once the store accepts the write it can commit even if the screen
			// closes. Finish the MessagePosted handoff to the original Workers.
			let result = match quoted {
				Ok(quoted) => self.post(&room_id, text, reply_to, quoted).await,
				Err(reason) => Err(reason),
			};
			return Some(match result {
				Ok(ok) => answer_ok("post", req_id, ok),
				Err(reason) => error_reply(Some(req_id), reason),
			});
		}
		tokio::select! {
			biased;
			_ = ended => Some(close_screen(open)),
			answer = self.apply_open(op, product.as_ref(), later) => answer,
		}
	}

	async fn apply_open(
		&self,
		op: PageOp,
		product: Option<&ProductScreen>,
		later: &mpsc::UnboundedSender<Value>,
	) -> Option<Value> {
		let (name, req_id) = (op.name(), op.req_id());
		if let PageOp::Reactions { room_id, message_id, .. } = op {
			let request = ProductChatReactionsQueryRequest { room_id, message_id };
			let query = self.store().query_reactions(&self.product_id, request);
			let later = later.clone();
			tokio::spawn(async move {
				let answer = reactions_json(query.await);
				let _ = later.unbounded_send(answer_ok(name, req_id, answer));
			});
			return None;
		}
		let failure = match &op {
			PageOp::Retry { message_id, .. } => Some((message_id, FailureAction::Retry)),
			PageOp::SendAsNew { message_id, .. } => Some((message_id, FailureAction::SendAsNew)),
			PageOp::Discard { message_id, .. } => Some((message_id, FailureAction::Discard)),
			_ => None,
		};
		let result = if let Some((message_id, action)) = failure {
			self.store()
				.act_on_failure(
					self.product_id.clone(),
					op.room_id().to_owned(),
					message_id.clone(),
					action,
				)
				.await
				.map(|applied| json!({ "applied": applied }))
				.map_err(|error| refused(op.room_id(), error))
		} else if let Some(ProductScreen { room, .. }) = product {
			return on_product_room(self, op, Arc::clone(room), later);
		} else {
			self.on_host_room(op).await
		};
		Some(match result {
			Ok(ok) => answer_ok(name, req_id, ok),
			Err(reason) => error_reply(Some(req_id), reason),
		})
	}

	/// Apply `op` in a room the host stores.
	async fn on_host_room(&self, op: PageOp) -> Result<Value, String> {
		match op {
			PageOp::Edit { room_id, message_id, text, .. } => {
				self.edit(&room_id, &message_id, text).await
			},
			PageOp::React { room_id, message_id, emoji, placed, .. } => {
				self.react(&room_id, &message_id, &emoji, placed).await
			},
			PageOp::Seen { room_id, message_id, .. } => self.seen(&room_id, &message_id).await,
			op => Err(format!(
				"room {:?} is not open as a product-sourced room; only those rooms support paging, jumps and deletes",
				op.room_id()
			)),
		}
	}

	/// Open `room_id` as a phone opens it: the core's screen of a room whose
	/// product keeps its messages, or the refusals of a room the host stores.
	async fn open_room(&self, room_id: String) -> Result<OpenRoom, String> {
		let ended = self.store().room_declaration_ended(&self.product_id, &room_id);
		let room = self
			.store()
			.room(&self.product_id, &room_id)
			.await
			.map_err(|error| refused(&room_id, error))?
			.ok_or_else(|| refused(&room_id, ChatStoreError::UnknownRoom))?;
		let refusals = self.store().subscribe_refusals(&self.product_id, &room_id);
		let product = if room.config.product_source {
			let (relay, events) = mpsc::unbounded();
			let room = self
				.store()
				.open_product_room(&self.product_id, &room_id, Arc::new(WindowRelay(relay)))
				.await
				.map_err(|error| refused(&room_id, error))?;
			Some(ProductScreen { room, events })
		} else {
			None
		};
		Ok(OpenRoom { room_id, ended, refusals, product })
	}

	async fn quote(&self, room_id: &str, reply_to: Option<&str>) -> Result<Option<String>, String> {
		match reply_to {
			Some(id) => Ok(Some(self.message(room_id, id).await?.stored_id)),
			None => Ok(None),
		}
	}

	/// Keep a text the user sent. Exactly one of the host and the core tells
	/// the product, as the store decides: the core sends a user action, or
	/// the host a `MessagePosted` to every live worker.
	async fn post(
		&self,
		room_id: &str,
		text: String,
		reply_to: Option<String>,
		quoted: Option<String>,
	) -> Result<Value, String> {
		let workers: Vec<_> = self.lock_workers().live.values().cloned().collect();
		let body = ChatMessageBody::Text { text: text.clone() };
		let sent = self
			.store()
			.append_user_message(&self.product_id, room_id, None, body, quoted, None)
			.await
			.map_err(|error| refused(room_id, error))?;
		self.log.user_message(
			&self.product_id,
			room_id,
			Some(&sent.message.message_id),
			&sent.message.body,
			reply_to.as_deref(),
		);
		let workers = match sent.route {
			NativeChatSendRoute::UserAction => Value::Null,
			NativeChatSendRoute::MessagePosted => {
				let posted = ChatActionPayload::MessagePosted(ChatMessageContent::Text { text });
				Value::from(
					Self::publish(workers, room_id, posted).map_err(|error| error.to_string())?,
				)
			},
		};
		Ok(json!({
			"type": "Posted",
			"route": route_name(sent.route),
			"message": message_json(&sent.message),
			"workers": workers,
		}))
	}

	async fn edit(&self, room_id: &str, message_id: &str, text: String) -> Result<Value, String> {
		let body = ChatMessageBody::Text { text };
		let message = self
			.store()
			.edit_user_message(&self.product_id, room_id, message_id, body, None)
			.await
			.map_err(|error| refused(room_id, error))?;
		Ok(json!({ "type": "Edited", "message": message_json(&message) }))
	}

	async fn react(
		&self,
		room_id: &str,
		message_id: &str,
		emoji: &str,
		placed: bool,
	) -> Result<Value, String> {
		let product = &self.product_id;
		let reacted = if placed {
			self.store().place_user_reaction(product, room_id, message_id, emoji).await
		} else {
			self.store().remove_user_reaction(product, room_id, message_id, emoji).await
		};
		reacted.map_err(|error| refused(room_id, error))?;
		Ok(json!({ "type": "Reacted" }))
	}

	/// Mark the room seen up to `message_id`, the newest message on screen.
	async fn seen(&self, room_id: &str, message_id: &str) -> Result<Value, String> {
		let order = self.message(room_id, message_id).await?.order;
		let outcome = self
			.store()
			.mark_room_seen(&self.product_id, room_id, Some(order))
			.await
			.map_err(|error| refused(room_id, error))?;
		Ok(json!({ "type": "Seen", "messages": outcome.messages }))
	}

	/// The message `message_id` of the room `room_id`, by the id the product
	/// knows it by.
	async fn message(&self, room_id: &str, message_id: &str) -> Result<NativeChatMessage, String> {
		let room = self
			.store()
			.room(&self.product_id, room_id)
			.await
			.map_err(|error| refused(room_id, error))?;
		if room.is_none() {
			return Err(refused(room_id, ChatStoreError::UnknownRoom));
		}
		self.store()
			.messages(&self.product_id, room_id, None, None)
			.await
			.map_err(|error| refused(room_id, error))?
			.into_iter()
			.find(|message| message.message_id == message_id)
			.ok_or_else(|| format!("unknown message {message_id:?}"))
	}

	/// Publish one action to every live worker, answering how many took it,
	/// or the first refusal once every worker was offered it.
	fn publish(
		workers: Vec<Arc<PublishAction>>,
		room_id: &str,
		payload: ChatActionPayload,
	) -> Result<usize, ProductRuntimeError> {
		let item = HostChatActionSubscribeItem {
			room_id: room_id.to_owned(),
			peer: PEER.to_owned(),
			payload,
		};
		let mut accepted = 0;
		let mut refusal = None;
		for publish in workers {
			match publish(item.clone()) {
				Ok(()) => accepted += 1,
				Err(ProductRuntimeError::Closed) => {},
				Err(error) => {
					refusal.get_or_insert(error);
				},
			}
		}
		refusal.map_or(Ok(accepted), Err)
	}
}

/// What the open room tells the page next: a refusal of a room the host
/// stores, the window of a room whose product keeps its messages, or that the
/// core closed that window. With no room open, it never comes.
async fn next_open_event(open: &mut Option<OpenRoom>) -> Value {
	let Some(OpenRoom { room_id, ended, refusals, product }) = open else {
		return std::future::pending().await;
	};
	let window = async {
		match product {
			Some(screen) => screen.events.next().await,
			None => std::future::pending().await,
		}
	};
	tokio::select! {
		biased;
		_ = ended => {},
		Some(refusal) = refusals.next() => return refusal_json(room_id, &refusal),
		update = window => if let Some(update) = update {
			return window_json(room_id, &update);
		},
	}
	close_screen(open)
}

fn close_screen(open: &mut Option<OpenRoom>) -> Value {
	let room = open.take().expect("only an open room can close");
	json!({ "kind": "roomClosed", "roomId": room.room_id })
}

/// Apply `op` on the core's screen of a room whose product keeps its
/// messages. What waits for the product answers through `later`.
fn on_product_room(
	surface: &ChatSurface,
	op: PageOp,
	room: Arc<NativeProductRoom>,
	later: &mpsc::UnboundedSender<Value>,
) -> Option<Value> {
	let (name, req_id) = (op.name(), op.req_id());
	let mut answer: BoxFuture<'static, Value> = match op {
		PageOp::Seen { message_id, .. } => {
			room.mark_seen(vec![message_id]);
			return Some(answer_ok(name, req_id, json!({ "type": "Seen" })));
		},
		PageOp::Reload { .. } => {
			room.reload();
			return Some(answer_ok(name, req_id, json!({ "type": "Reloading" })));
		},
		PageOp::Post { room_id, text, reply_to, .. } => {
			let log = Arc::clone(&surface.log);
			let product = surface.product_id.clone();
			async move {
				let outcome = room.send_text(text.clone(), reply_to.clone()).await;
				if outcome == NativeProductRoomActionOutcome::Done && log.is_on() {
					let body = ChatMessageBody::Text { text };
					log.user_message(&product, &room_id, None, &body, reply_to.as_deref());
				}
				outcome_json(outcome)
			}
			.boxed()
		},
		PageOp::Edit { message_id, text, .. } => {
			async move { outcome_json(room.edit(message_id, text).await) }.boxed()
		},
		PageOp::React { message_id, emoji, .. } => {
			async move { outcome_json(room.toggle_reaction(message_id, emoji).await) }.boxed()
		},
		PageOp::Delete { message_id, .. } => {
			async move { outcome_json(room.delete(message_id).await) }.boxed()
		},
		PageOp::Older { .. } => async move { page_json(room.load_older().await) }.boxed(),
		PageOp::Newer { .. } => async move { page_json(room.load_newer().await) }.boxed(),
		PageOp::Jump { message_id, .. } => {
			async move { json!({ "found": room.jump_to(message_id).await }) }.boxed()
		},
		// `apply` handles these for both kinds of room.
		PageOp::Open { .. } |
		PageOp::Reactions { .. } |
		PageOp::Retry { .. } |
		PageOp::SendAsNew { .. } |
		PageOp::Discard { .. } => return None,
	};
	// Capture the screen's current epoch before a restart can replace it
	// while the spawned task is waiting to run.
	if let Some(ok) = answer.as_mut().now_or_never() {
		return Some(answer_ok(name, req_id, ok));
	}
	let later = later.clone();
	tokio::spawn(async move {
		let ok = answer.await;
		let _ = later.unbounded_send(answer_ok(name, req_id, ok));
	});
	None
}

/// The next state of the page's Worker, as the core sees it. Without an
/// installed engine, it never comes.
async fn next_worker_state(
	states: &mut Option<mpsc::UnboundedReceiver<WorkerState>>,
) -> WorkerState {
	loop {
		match states.as_mut() {
			None => std::future::pending().await,
			Some(receiver) => match receiver.next().await {
				Some(state) => return state,
				None => *states = None,
			},
		}
	}
}

/// Why the store did not take a change to the room `room_id`.
fn refused(room_id: &str, error: ChatStoreError) -> String {
	match error {
		ChatStoreError::UnknownRoom => format!("unknown room {room_id:?}"),
		error => error.to_string(),
	}
}

fn frame(value: &Value) -> Message {
	Message::Text(value.to_string())
}

fn error_reply(req_id: Option<u64>, message: String) -> Value {
	json!({ "kind": "error", "reqId": req_id, "message": message })
}

fn answer_ok(op: &str, req_id: u64, ok: Value) -> Value {
	json!({ "kind": "answer", "op": op, "reqId": req_id, "ok": ok })
}

fn route_name(route: NativeChatSendRoute) -> &'static str {
	match route {
		NativeChatSendRoute::MessagePosted => "MessagePosted",
		NativeChatSendRoute::UserAction => "UserAction",
	}
}

fn refusal_json(room_id: &str, refusal: &NativeChatRefusal) -> Value {
	json!({
		"kind": "refusal",
		"roomId": room_id,
		"messageId": refusal.message_id,
		"action": match refusal.action {
			NativeChatRefusedAction::Message => "Message",
			NativeChatRefusedAction::Edit => "Edit",
			NativeChatRefusedAction::Reaction => "Reaction",
			NativeChatRefusedAction::Delete => "Delete",
		},
		"reason": refusal.reason,
	})
}

/// The page's view of a room: what the product declared, and its chat list
/// row as the core decides it.
fn room_json(room: &NativeChatRoom, row: &ChatListRow) -> Value {
	json!({
		"roomId": room.room_id,
		"name": room.name,
		"description": room.description,
		"icon": chat_room_icon_text(room.icon.as_ref()),
		"placeholder": room.placeholder,
		"config": config_json(&room.config),
		"footer": footer_json(&room.footer),
		"list": list_json(room, row),
	})
}

/// The chat list row of a room. The line is an activity, a reaction, the
/// message the preview names, or the newest message the host holds. The
/// badge is the one the product declared, else the unread count of the host.
fn list_json(room: &NativeChatRoom, row: &ChatListRow) -> Value {
	let (message, reaction, activity) = match &row.line {
		ChatListLine::HostLastMessage => (room.last_message.as_ref(), None, None),
		ChatListLine::Message(message) => (Some(message), None, None),
		ChatListLine::Reaction(reaction) => (None, Some(reaction), None),
		ChatListLine::Activity(activity) => (None, None, Some(activity)),
	};
	let badge = match &row.badge {
		Some(ChatRoomBadge::UnreadCount { count: 0 }) => Value::Null,
		Some(ChatRoomBadge::UnreadCount { count }) => {
			json!({ "type": "UnreadCount", "count": count })
		},
		Some(ChatRoomBadge::Image { icon }) => {
			json!({ "type": "Image", "icon": chat_room_icon_text(Some(icon)) })
		},
		None if room.unseen_count == 0 => Value::Null,
		None => json!({ "type": "UnreadCount", "count": room.unseen_count }),
	};
	json!({
		"text": message.map(|message: &ChatPreviewMessage| preview_text(&message.body)),
		"origin": message.map(|message| &message.origin.participant_id),
		"lastReaction": reaction.map(|reaction| json!({
			"emoji": reaction.emoji,
			"byUser": reaction.by_user,
			"messageId": reaction.message.as_ref().map(|message| &message.message_id),
			"removed": reaction.removed,
		})),
		"unseenReaction": row.unseen_reaction,
		"badge": badge,
		"pinned": row.pinned,
		"activity": activity.map(|activity| json!({
			"text": activity.text,
			"ongoing": activity.ongoing,
		})),
	})
}

fn config_json(config: &ChatRoomConfig) -> Value {
	json!({
		"productSource": config.product_source,
		"reactionDetails": config.reaction_details,
	})
}

fn footer_json(footer: &ChatRoomFooter) -> Value {
	match footer {
		ChatRoomFooter::TextInput => json!({ "type": "TextInput" }),
		ChatRoomFooter::Empty => json!({ "type": "Empty" }),
		ChatRoomFooter::Card(card) => json!({
			"type": "Card",
			"messageType": card.message_type,
			"payload": hex::encode(&card.payload),
		}),
	}
}

fn outbox_json(status: &ChatOutboxStatus) -> Value {
	match status {
		ChatOutboxStatus::Sending => json!({ "type": "Sending" }),
		ChatOutboxStatus::Failed { failure, retryable } => {
			let (failure, reason) = match failure {
				ChatOutboxFailure::Refused { product_reason } => {
					("Refused", product_reason.clone().map(ProductReason::into_text))
				},
				ChatOutboxFailure::GaveUp => ("GaveUp", None),
				ChatOutboxFailure::Stale => ("Stale", None),
			};
			json!({ "type": "Failed", "failure": failure, "reason": reason, "retryable": retryable })
		},
	}
}

/// The page's view of one message. `messageId` is the id the product knows it
/// by, and `order` its place in the room.
fn message_json(message: &NativeChatMessage) -> Value {
	json!({
		"messageId": message.message_id,
		"origin": message.origin.participant_id,
		"timestamp": message.timestamp,
		"body": body_json(&message.body),
		"status": status_name(message.status),
		"outbox": message.outbox.as_ref().map(outbox_json),
		"replyTo": message.reply_to_message_id,
		"editedAt": message.edited_at,
		"reactions": summaries_json(&message.reactions),
		"preview": preview_text(&message.body),
		"request": message.request,
		"unread": message.unread,
		"order": message.order,
	})
}

/// The page's view of one message of the window of a room whose product
/// keeps its messages. The window holds them in display order, so they carry
/// no `order`. `quote` is the line of the quoted message, which the window
/// may not hold.
fn window_message_json(entry: &NativeProductRoomMessage) -> Value {
	let message = &entry.message;
	json!({
		"messageId": message.message_id,
		"origin": message.origin.participant_id,
		"timestamp": message.timestamp,
		"body": body_json(&message.body),
		"status": status_name(message.status),
		"outbox": entry.outbox.as_ref().map(outbox_json),
		"replyTo": message.reply.as_ref().map(|reply| &reply.message_id),
		"quote": message
			.reply
			.as_ref()
			.and_then(|reply| reply.preview.as_ref())
			.map(|preview| preview_text(&preview.body)),
		"editedAt": message.edited_at,
		"reactions": summaries_json(&message.reactions),
		"preview": preview_text(&message.body),
		"request": message.request,
		"unread": entry.unread,
	})
}

fn summaries_json(reactions: &[ChatReactionSummary]) -> Vec<Value> {
	reactions
		.iter()
		.map(|reaction| {
			json!({
				"emoji": reaction.emoji,
				"count": reaction.count,
				"reactedByUser": reaction.reacted_by_user,
				"unseen": reaction.unseen,
			})
		})
		.collect()
}

/// What the core's screen of a room whose product keeps its messages shows:
/// its messages, oldest first, whether each end has more, and whether the
/// product answers.
fn window_json(room_id: &str, window: &NativeProductRoomWindow) -> Value {
	let edge = |edge: NativeProductRoomEdge| match edge {
		NativeProductRoomEdge::Loading => "Loading",
		NativeProductRoomEdge::More => "More",
		NativeProductRoomEdge::End => "End",
		NativeProductRoomEdge::Failed => "Failed",
	};
	json!({
		"kind": "window",
		"roomId": room_id,
		"messages": window.messages.iter().map(window_message_json).collect::<Vec<_>>(),
		"older": edge(window.older),
		"newer": edge(window.newer),
		"readiness": match window.readiness {
			NativeProductRoomReadiness::Loading => "Loading",
			NativeProductRoomReadiness::Ready => "Ready",
			NativeProductRoomReadiness::Unavailable => "Unavailable",
		},
	})
}

/// How an action of the user in a room whose product keeps its messages
/// ended. A refusal is an answer of the product, not a failure of the host.
fn outcome_json(outcome: NativeProductRoomActionOutcome) -> Value {
	match outcome {
		NativeProductRoomActionOutcome::Done => json!({ "outcome": "Done" }),
		NativeProductRoomActionOutcome::QuoteUnavailable => {
			json!({ "outcome": "QuoteUnavailable" })
		},
		NativeProductRoomActionOutcome::Refused { reason } => {
			json!({ "outcome": "Refused", "reason": reason })
		},
		NativeProductRoomActionOutcome::Unknown => json!({ "outcome": "Unknown" }),
	}
}

fn page_json(page: NativeProductRoomPage) -> Value {
	match page {
		NativeProductRoomPage::Added { count } => json!({ "page": "Added", "count": count }),
		NativeProductRoomPage::End => json!({ "page": "End" }),
		NativeProductRoomPage::Busy => json!({ "page": "Busy" }),
		NativeProductRoomPage::Failed => json!({ "page": "Failed" }),
		NativeProductRoomPage::Unavailable => json!({ "page": "Unavailable" }),
	}
}

fn reactions_json(reactions: NativeProductRoomReactions) -> Value {
	match reactions {
		NativeProductRoomReactions::Reactions { reactions } => json!({
			"type": "Reactions",
			"reactions": reactions
				.iter()
				.map(|reaction| json!({
					"participantId": reaction.participant_id,
					"emoji": reaction.emoji,
					"timestamp": reaction.timestamp,
				}))
				.collect::<Vec<_>>(),
		}),
		NativeProductRoomReactions::NotAvailable => json!({ "type": "NotAvailable" }),
		NativeProductRoomReactions::Failed => json!({ "type": "Failed" }),
	}
}

fn worker_state_json(state: &WorkerState) -> Value {
	let state = match state {
		WorkerState::Idle => "Idle",
		WorkerState::Pending => "Pending",
		WorkerState::Running { .. } => "Running",
	};
	json!({ "kind": "workerState", "state": state })
}

/// The name a status has on the wire.
fn status_name(status: ChatMessageStatus) -> &'static str {
	match status {
		ChatMessageStatus::Preparing => "Preparing",
		ChatMessageStatus::Sent => "Sent",
		ChatMessageStatus::Delivered => "Delivered",
		ChatMessageStatus::Read => "Read",
		ChatMessageStatus::Failed => "Failed",
	}
}

/// The chat list text of a message body: its text, the `alt` of its first
/// media item, the line of an event, a call or a payment, the `alt` of a
/// custom message, or a generic line.
fn preview_text(body: &ChatMessageBody) -> String {
	let text = match body {
		ChatMessageBody::Text { text } => Some(text.clone()),
		ChatMessageBody::RichText { text, media } => text
			.clone()
			.or_else(|| media.first().and_then(|item| media_meta(item).alt.clone())),
		ChatMessageBody::Event(event) => Some(event_line(*event).to_owned()),
		ChatMessageBody::Call(call) => Some(call_line(call)),
		ChatMessageBody::Payment(payment) => Some(format!("Payment of {}", payment.amount)),
		ChatMessageBody::Custom { alt, .. } => alt.clone(),
	};
	text.filter(|text| !text.trim().is_empty())
		.unwrap_or_else(|| SENT_A_MESSAGE.to_owned())
}

/// The page's view of a message body. Every field is kept, so the page draws
/// what the host holds.
fn body_json(body: &ChatMessageBody) -> Value {
	match body {
		ChatMessageBody::Text { text } => json!({ "type": "Text", "text": text }),
		ChatMessageBody::RichText { text, media } => json!({
			"type": "RichText",
			"text": text,
			"media": media.iter().map(media_json).collect::<Vec<_>>(),
		}),
		ChatMessageBody::Event(event) => json!({
			"type": "Event",
			"event": event_name(*event),
			"text": event_line(*event),
		}),
		ChatMessageBody::Call(call) => json!({
			"type": "Call",
			"video": call.video,
			"answeredAt": call.answered_at,
			"closed": call.closed.map(|closed| json!({ "at": closed.at, "byUser": closed.by_user })),
			"text": call_line(call),
		}),
		// A JSON number cannot hold every `u128`, so the amount is a string.
		ChatMessageBody::Payment(payment) => json!({
			"type": "Payment",
			"amount": payment.amount.to_string(),
			"legacy": payment.legacy,
		}),
		// The page has no renderer, so it shows the `alt` of a custom message.
		ChatMessageBody::Custom { message, alt } => json!({
			"type": "Custom",
			"messageType": message.message_type,
			"payload": hex::encode(&message.payload),
			"alt": alt,
		}),
	}
}

/// The name an event has on the wire.
fn event_name(event: ChatContactEvent) -> &'static str {
	match event {
		ChatContactEvent::RequestAccepted => "RequestAccepted",
		ChatContactEvent::ContactAdded => "ContactAdded",
		ChatContactEvent::LeftChat => "LeftChat",
		ChatContactEvent::Unavailable => "Unavailable",
		ChatContactEvent::Unsupported => "Unsupported",
	}
}

/// The line of an event about the conversation.
fn event_line(event: ChatContactEvent) -> &'static str {
	match event {
		ChatContactEvent::RequestAccepted => "Request accepted",
		ChatContactEvent::ContactAdded => "Contact added",
		ChatContactEvent::LeftChat => "Left the chat",
		ChatContactEvent::Unavailable => "Messages unavailable",
		ChatContactEvent::Unsupported => "Unsupported message",
	}
}

/// The line of a call: its kind, then how it stands.
fn call_line(call: &ChatCallRecord) -> String {
	let kind = if call.video { "Video call" } else { "Audio call" };
	let state = match (call.answered_at, call.closed) {
		(None, None) => "ringing",
		(Some(_), None) => "ongoing",
		(Some(_), Some(_)) => "ended",
		(None, Some(_)) => "not answered",
	};
	format!("{kind}, {state}")
}

fn media_meta(item: &ChatMediaItem) -> &ChatMediaMeta {
	match item {
		ChatMediaItem::Image { meta, .. } |
		ChatMediaItem::Video { meta, .. } |
		ChatMediaItem::File { meta, .. } => meta,
	}
}

fn media_json(item: &ChatMediaItem) -> Value {
	let (kind, resource, file_name) = match item {
		ChatMediaItem::Image { resource, .. } => ("Image", resource, None),
		ChatMediaItem::Video { resource, .. } => ("Video", resource, None),
		ChatMediaItem::File { resource, file_name, .. } => ("File", resource, Some(file_name)),
	};
	let meta = media_meta(item);
	json!({
		"kind": kind,
		"resource": resource_json(resource),
		"fileName": file_name,
		"meta": {
			"mimeType": meta.mime_type,
			"sizeBytes": meta.size_bytes,
			"width": meta.width,
			"height": meta.height,
			"placeholder": meta.placeholder,
			"alt": meta.alt,
		},
	})
}

/// The page's view of a resource. The ticket of a HOP file opens it, so the
/// page gets the node and the size only.
fn resource_json(resource: &ChatResource) -> Value {
	let ChatResource::Hop { identifier, node, size, .. } = resource;
	json!({
		"type": "Hop",
		"size": size,
		"node": node,
		"identifier": format!("0x{}", hex::encode(identifier)),
	})
}

#[cfg(test)]
mod tests;
