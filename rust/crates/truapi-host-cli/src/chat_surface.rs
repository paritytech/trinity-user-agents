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
//! When `TRUAPI_CHAT_LOG` names a path, what the store accepts from the core
//! and the messages the user sends from the page are written to it, as the
//! in-memory chat host of `signing-host` and `pairing-host` writes them.

use std::{
	collections::BTreeMap,
	path::{Path, PathBuf},
	sync::{Arc, Mutex, Weak},
	time::Duration,
};

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
	io::{AsyncRead, AsyncWrite},
	sync::watch,
	time::MissedTickBehavior,
};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};
use tracing::warn;
use truapi::{
	ProductRuntime, ProductRuntimeError,
	chat_store::{
		ChatStoreError, NativeChatMessage, NativeChatRefusal, NativeChatRefusedAction,
		NativeChatRoom, NativeChatSendRoute, SqliteChatStore,
	},
	host_logic::chat_rooms::{
		ChatListLine, ChatListOrderKey, ChatListRow, ChatListRowFacts, chat_list_order,
		chat_list_row,
	},
	latest::{
		ChatActionPayload, ChatCallRecord, ChatContactEvent, ChatMediaItem, ChatMediaMeta,
		ChatMessageBody, ChatMessageContent, ChatMessageStatus, ChatPreviewMessage, ChatResource,
		ChatRoomBadge, ChatRoomConfig, ChatRoomFooter, HostChatActionSubscribeItem,
	},
	platform::{ChatPlatform, ProductId, chat_room_icon_text},
};

use crate::chat_log::{ChatLog, LoggedChat};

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

/// How often an open page reads the revision of the store. The core settles
/// the user actions it sends in the store itself, so the page does not see
/// every write of the store come by.
const STORE_POLL: Duration = Duration::from_millis(100);

/// The text of a message that has no text of its own.
const SENT_A_MESSAGE: &str = "Sent a message";

/// A worker connection the page delivers chat actions to.
pub trait ChatWorker: Send + Sync {
	/// Queue `item` for the product's `chat.actionSubscribe()`.
	fn publish_chat_action(
		&self,
		item: HostChatActionSubscribeItem,
	) -> Result<(), ProductRuntimeError>;
}

impl ChatWorker for ProductRuntime {
	fn publish_chat_action(
		&self,
		item: HostChatActionSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.control().publish_chat_action(item)
	}
}

/// The chat store of one `dev` run. It lives in a private directory that is
/// removed when the store is dropped, so every run starts with no rooms.
pub struct DevChatStore {
	store: Arc<SqliteChatStore>,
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
			.context("open the dev chat store")?;
		Ok(Self { store: Arc::new(store), log: Arc::new(log), _directory: directory })
	}

	/// The store, which the page reads and changes, and which takes the user
	/// actions of the core.
	pub fn store(&self) -> &Arc<SqliteChatStore> {
		&self.store
	}

	/// The host runtime serves Chat from this: the store, through a
	/// [`LoggedChat`] when the log names a path.
	pub fn platform(&self) -> Arc<dyn ChatPlatform> {
		let store: Arc<dyn ChatPlatform> = self.store.clone();
		if !self.log.is_on() {
			return store;
		}
		LoggedChat::new(store, self.log.clone())
	}
}

/// Live worker connections, keyed by attachment order.
#[derive(Default)]
struct Workers {
	next: u64,
	live: BTreeMap<u64, Weak<dyn ChatWorker>>,
}

/// The development chat page for one host.
pub struct ChatSurface {
	store: Arc<SqliteChatStore>,
	/// Where the messages the user sends are written, as the core's are.
	log: Arc<ChatLog>,
	worker_bundle: Option<PathBuf>,
	/// The product whose rooms the page shows and acts on.
	product_id: ProductId,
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
	/// The user places or removes a reaction.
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
	/// The user opened a room, whose refusals the page shows from now on.
	Open { room_id: String },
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
type Refusals = futures::channel::mpsc::UnboundedReceiver<NativeChatRefusal>;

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
			store: chat.store.clone(),
			log: chat.log.clone(),
			worker_bundle,
			product_id,
			workers: Mutex::new(Workers::default()),
			connected: watch::channel(0).0,
		})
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
		self.workers.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
	}

	/// Deliver the page's actions to `worker` until the returned attachment
	/// is dropped.
	pub fn attach_worker(self: &Arc<Self>, worker: &Arc<dyn ChatWorker>) -> WorkerAttachment {
		let mut workers = self.lock_workers();
		let id = workers.next;
		workers.next += 1;
		workers.live.insert(id, Arc::downgrade(worker));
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

	/// Serve one page connection: send the snapshot, then every change of the
	/// store, of the workers and of the refusals of the open room, and apply
	/// each operation the page sends.
	pub async fn serve_ws<S>(self: &Arc<Self>, ws: WebSocketStream<S>) -> Result<()>
	where
		S: AsyncRead + AsyncWrite + Unpin,
	{
		let (mut write, mut read) = ws.split();
		let mut connected = self.connected.subscribe();
		let revision = self.store.commit_revision().await?;
		let view = self.view().await?;
		let workers = *connected.borrow_and_update();
		write.send(frame(&self.snapshot(&view, workers))).await?;
		let mut shown = Shown::default();
		// The snapshot carries the whole view.
		shown.advance(revision, view);
		let mut open: Option<(String, Refusals)> = None;
		let mut poll = tokio::time::interval(STORE_POLL);
		poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
		loop {
			let frames = tokio::select! {
				_ = poll.tick() => self.changes(&mut shown).await,
				changed = connected.changed() => {
					if changed.is_err() {
						break;
					}
					vec![json!({ "kind": "workers", "connected": *connected.borrow_and_update() })]
				},
				refusal = next_refusal(&mut open) => match refusal {
					Some((room_id, refusal)) => vec![refusal_json(&room_id, &refusal)],
					None => {
						open = None;
						continue;
					},
				},
				message = read.next() => match message {
					Some(Ok(Message::Text(text))) => {
						let reply = self.apply(&text, &mut open).await;
						// The change first, so the page draws it before it
						// reads the answer.
						let mut frames = self.changes(&mut shown).await;
						frames.extend(reply);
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
		let rooms = self.store.list_rooms(&self.product_id).await?;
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
			let messages = self.store.messages(&self.product_id, &room.room_id, None, None).await?;
			view.messages
				.push((room.room_id.clone(), messages.iter().map(message_json).collect()));
		}
		Ok(view)
	}

	/// What changed in the store since `shown`, as frames for the page.
	async fn changes(&self, shown: &mut Shown) -> Vec<Value> {
		match self.read_change(shown).await {
			Ok(Some((revision, view))) => shown.advance(revision, view),
			Ok(None) => Vec::new(),
			Err(error) => {
				warn!(%error, "the dev chat page cannot read the chat store");
				Vec::new()
			},
		}
	}

	async fn read_change(&self, shown: &Shown) -> Result<Option<(u64, View)>, ChatStoreError> {
		let revision = self.store.commit_revision().await?;
		if shown.revision == Some(revision) {
			return Ok(None);
		}
		Ok(Some((revision, self.view().await?)))
	}

	/// Apply one page operation, and answer the reply that names its request,
	/// if it has one.
	async fn apply(&self, text: &str, open: &mut Option<(String, Refusals)>) -> Option<Value> {
		let op = match serde_json::from_str::<PageOp>(text) {
			Ok(op) => op,
			Err(error) => return Some(error_reply(None, format!("malformed op: {error}"))),
		};
		let (name, req_id, changed) = match op {
			PageOp::Open { room_id } => {
				let refusals = self.store.subscribe_refusals(&self.product_id, &room_id);
				*open = Some((room_id, refusals));
				return None;
			},
			PageOp::Post { req_id, room_id, text, reply_to } => {
				("post", req_id, self.post(&room_id, text, reply_to).await)
			},
			PageOp::Edit { req_id, room_id, message_id, text } => {
				("edit", req_id, self.edit(&room_id, &message_id, text).await)
			},
			PageOp::React { req_id, room_id, message_id, emoji, placed } => {
				("react", req_id, self.react(&room_id, &message_id, &emoji, placed).await)
			},
			PageOp::Seen { req_id, room_id, message_id } => {
				("seen", req_id, self.seen(&room_id, &message_id).await)
			},
		};
		Some(match changed {
			Ok(ok) => answer_ok(name, req_id, ok),
			Err(reason) => error_reply(Some(req_id), reason),
		})
	}

	/// Keep a text the user sent. Exactly one of the host and the core tells
	/// the product, as the store decides: the core sends a user action, or
	/// the host a `MessagePosted` to every live worker.
	async fn post(
		&self,
		room_id: &str,
		text: String,
		reply_to: Option<String>,
	) -> Result<Value, String> {
		let quoted = match &reply_to {
			Some(message_id) => Some(self.message(room_id, message_id).await?.stored_id),
			None => None,
		};
		let body = ChatMessageBody::Text { text: text.clone() };
		let sent = self
			.store
			.append_user_message(&self.product_id, room_id, None, body, quoted, None)
			.await
			.map_err(|error| refused(room_id, error))?;
		self.log.user_message(
			&self.product_id,
			room_id,
			&sent.message.message_id,
			&sent.message.body,
			reply_to.as_deref(),
		);
		let workers = match sent.route {
			NativeChatSendRoute::UserAction => Value::Null,
			NativeChatSendRoute::MessagePosted => {
				let posted = ChatActionPayload::MessagePosted(ChatMessageContent::Text { text });
				Value::from(self.publish(room_id, posted).map_err(|error| error.to_string())?)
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
			.store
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
			self.store.place_user_reaction(product, room_id, message_id, emoji).await
		} else {
			self.store.remove_user_reaction(product, room_id, message_id, emoji).await
		};
		reacted.map_err(|error| refused(room_id, error))?;
		Ok(json!({ "type": "Reacted" }))
	}

	/// Mark the room seen up to `message_id`, the newest message on screen.
	async fn seen(&self, room_id: &str, message_id: &str) -> Result<Value, String> {
		let order = self.message(room_id, message_id).await?.order;
		let outcome = self
			.store
			.mark_room_seen(&self.product_id, room_id, Some(order))
			.await
			.map_err(|error| refused(room_id, error))?;
		Ok(json!({ "type": "Seen", "messages": outcome.messages }))
	}

	/// The message `message_id` of the room `room_id`, by the id the product
	/// knows it by.
	async fn message(&self, room_id: &str, message_id: &str) -> Result<NativeChatMessage, String> {
		let room = self
			.store
			.room(&self.product_id, room_id)
			.await
			.map_err(|error| refused(room_id, error))?;
		if room.is_none() {
			return Err(refused(room_id, ChatStoreError::UnknownRoom));
		}
		self.store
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
		&self,
		room_id: &str,
		payload: ChatActionPayload,
	) -> Result<usize, ProductRuntimeError> {
		let item = HostChatActionSubscribeItem {
			room_id: room_id.to_owned(),
			peer: PEER.to_owned(),
			payload,
		};
		let workers: Vec<_> = self.lock_workers().live.values().filter_map(Weak::upgrade).collect();
		let mut accepted = 0;
		let mut refusal = None;
		for worker in workers {
			match worker.publish_chat_action(item.clone()) {
				Ok(()) => accepted += 1,
				Err(error) => {
					refusal.get_or_insert(error);
				},
			}
		}
		refusal.map_or(Ok(accepted), Err)
	}
}

/// The next refusal of the open room. With no room open, it never comes.
async fn next_refusal(
	open: &mut Option<(String, Refusals)>,
) -> Option<(String, NativeChatRefusal)> {
	match open {
		Some((room_id, refusals)) => {
			refusals.next().await.map(|refusal| (room_id.clone(), refusal))
		},
		None => std::future::pending().await,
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

/// The page's view of one message. `messageId` is the id the product knows it
/// by, and `order` its place in the room.
fn message_json(message: &NativeChatMessage) -> Value {
	json!({
		"messageId": message.message_id,
		"origin": message.origin.participant_id,
		"timestamp": message.timestamp,
		"body": body_json(&message.body),
		"status": status_name(message.status),
		"replyTo": message.reply_to_message_id,
		"editedAt": message.edited_at,
		"reactions": message.reactions.iter().map(|reaction| json!({
			"emoji": reaction.emoji,
			"count": reaction.count,
			"reactedByUser": reaction.reacted_by_user,
			"unseen": reaction.unseen,
		})).collect::<Vec<_>>(),
		"preview": preview_text(&message.body),
		"request": message.request,
		"unread": message.unread,
		"order": message.order,
	})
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
