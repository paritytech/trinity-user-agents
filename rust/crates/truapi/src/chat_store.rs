//! Dedicated Rust-owned chat storage over SQLite.
//!
//! The store owns product-room lifecycle, declarations, messages, reactions,
//! the feed update transaction and the outbox of the user's sends. It uses its
//! own SQLite file with its own migrations, opened by the app and supplied by
//! path through the native host configuration. The core database
//! (`core.sqlite3`) keeps no chat tables.
//!
//! Product rooms are keyed by `(product_id, room_id)`. A chat key is stored on
//! each room and namespaces product-pushed message ids; a `ChatExtension:`
//! prefix in a chat id does not make a room a product room. The store keeps
//! SCALE blobs verbatim for room configuration, preview, message bodies and
//! reactions summaries, and derives the columns that readers count or search.
//!
//! The app owns migrations; the notification extension and other light
//! readers use [`check_chat_store`] and [`chat_store_badge_projection`], which
//! open the file read-only and never migrate or boot the runtime.
//!
//! Exported types, functions and forwarding methods live here. The private
//! modules implement the operations.

mod dao;
mod database;
mod error;
mod feed;
mod import;
mod migration;
mod native;
mod outbox;
mod product_rooms;
mod queries;
mod registration;
mod rooms;
mod user_actions;

use std::{
	collections::{BTreeSet, HashMap},
	sync::{Arc, Mutex, Weak},
};

use error::OperationError;
use futures::channel::mpsc;
pub use migration::CHAT_SCHEMA_VERSION;
pub use outbox::{
	ChatOutboxNext, ChatOutboxRoom, ChatOutboxSession, FailureAction, OutboxDispatch, OutboxSender,
};
use parity_scale_codec::Encode;
pub use product_rooms::{
	NativeProductRoom, NativeProductRoomActionOutcome, NativeProductRoomEdge,
	NativeProductRoomMessage, NativeProductRoomObserver, NativeProductRoomPage,
	NativeProductRoomReactions, NativeProductRoomReadiness, NativeProductRoomWindow,
	ProductRoomActionAnswer, ProductRoomHub, ProductRoomLink, ProductRoomPageAnswer,
	ProductRoomReactionsAnswer, ProductRoomRoutes,
};
use product_rooms::{ProductRoomEvent, ProductRoomKey};
use rusqlite::Connection;
use tokio::sync::watch;
use truapi::latest::{
	ChatMessageBody, ChatMessageOrigin, ChatMessageStatus, ChatPreviewMessage, ChatReactionSummary,
	ChatRoomConfig, ChatRoomFooter, ImageSource, ProductChatUserActionRequest,
};

use crate::{
	CancellationToken, NativeSubscription, ProductId,
	host_logic::{
		chat_rooms::{ChatHostRoomSupport, ChatMessageAuthor, ChatOutboxStatus},
		session::SessionState,
	},
	store::Db,
};

/// A user action the core sends to the product of a room registered for user
/// actions, with what the store undoes when the product refuses it.
///
/// The store makes one in the transaction that keeps the change of the user,
/// and the core sends it once.
#[derive(Debug)]
pub struct PendingChatUserAction {
	/// The product of the room.
	pub product_id: ProductId,
	/// The action.
	pub request: ProductChatUserActionRequest,
	origin: Option<UserActionOrigin>,
	config_generation: u32,
	undo: PendingUndo,
}

/// Captured before waiting to write. A room can still be registered while
/// signed out: refuse its action rather than changing the delivery route.
#[derive(Debug, Clone)]
struct UserActionOrigin {
	owner: i64,
	session: Option<CancellationToken>,
	worker: Option<watch::Receiver<Option<u64>>>,
	outbox: Option<Weak<ChatOutboxSession>>,
}

#[derive(Debug)]
enum PendingUndo {
	Direct(ChatActionUndo),
	Tracked(Arc<UserActionOrigin>),
}

/// What refusing a user action undoes in the store.
#[derive(Debug, Clone)]
enum ChatActionUndo {
	/// A new message: mark it failed.
	FailMessage { message: ActedMessage },
	/// An edit: restore the body, the edit mark and the revision it replaced,
	/// while the message still shows this edit.
	RevertEdit { message: ActedMessage, edited_at: u64, body: Vec<u8>, previous: StoredRevision },
	/// Refused edits of a message: show `restored` while the message still
	/// shows `shown`.
	RewriteEdits { message: ActedMessage, shown: StoredRevision, restored: StoredRevision },
	/// A reaction the user placed: remove it.
	RemoveReaction { message: ActedMessage, emoji: String },
	/// A reaction the user removed: place it again.
	RestoreReaction { message: ActedMessage, emoji: String },
	/// A seen mark: the user still saw the message, so nothing changes.
	Nothing,
}

/// The stored message a user action changed. A message the store deletes and
/// keeps again under the same id, for example in a room the product declares
/// again after deleting it, takes a new order, so the verdict on an action on
/// the first message leaves the second one alone.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ActedMessage {
	stored_id: String,
	order: i64,
}

/// The body, edit mark and earlier revision of a message.
#[derive(Debug, Clone, PartialEq, Eq, Encode, parity_scale_codec::Decode)]
struct StoredRevision {
	body: Vec<u8>,
	edited_at: Option<u64>,
	revision_body: Option<Vec<u8>>,
	revision_edited_at: Option<u64>,
}

/// Edits and reactions in commit order, including actions already sent by a
/// runtime another one replaced. Dropping the action expires its ticket.
#[derive(Default)]
struct PendingUndos {
	reactions: Vec<(Weak<UserActionOrigin>, ChatActionUndo)>,
	edits: Vec<PendingEdits>,
}

/// Edits of one message that the user made one after another from `base`,
/// in commit order, while any of them waits for its verdict. `written` is
/// what the row shows as far as these edits know: a refusal that failed to
/// commit leaves it as it was.
struct PendingEdits {
	message: ActedMessage,
	base: StoredRevision,
	edits: Vec<PendingEdit>,
	written: StoredRevision,
}

/// One edit of the user and what the product said about it.
struct PendingEdit {
	ticket: Weak<UserActionOrigin>,
	body: Vec<u8>,
	edited_at: u64,
	verdict: EditVerdict,
}

/// What the product said about one edit, as far as the store knows. An edit
/// whose answer is unknown stays, like one the product kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditVerdict {
	Pending,
	Kept,
	Refused,
}

/// Why a chat store operation failed.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum ChatStoreError {
	/// Database access or the task serving it failed.
	#[error("chat database: {reason}")]
	Database {
		/// Why the database operation failed.
		reason: String,
	},
	/// The chat database is not configured for this operation.
	///
	/// This includes a room, owner or session that expired while waiting.
	#[error("chat database is not configured")]
	NotConfigured,
	/// The chat file has a schema version this build does not serve.
	#[error("chat schema version {found}, expected {expected}")]
	SchemaNotReady {
		/// Version found in the file.
		found: u32,
		/// Version this build expects.
		expected: u32,
	},
	/// The product hosts no room under this id.
	#[error("chat room not found")]
	UnknownRoom,
	/// The room holds no message under this id.
	#[error("chat message not found")]
	UnknownMessage,
	/// The host cannot keep the requested room configuration.
	#[error("unsupported chat room configuration")]
	UnsupportedConfig,
	/// Stored or supplied data cannot be represented.
	#[error("invalid chat data: {reason}")]
	InvalidData {
		/// What could not be represented.
		reason: String,
	},
	/// An import conflicts with data the store already holds. The import
	/// changed nothing.
	#[error("chat import conflict: {reason}")]
	ImportConflict {
		/// What conflicted.
		reason: String,
	},
	/// The host stores the messages of this room: read and write them
	/// through the store.
	#[error("the host stores the messages of this chat room")]
	HostStoredRoom,
	/// The product keeps the messages of this room: open it with
	/// `open_product_room`.
	#[error("the product keeps the messages of this chat room")]
	ProductStoredRoom,
}

/// What a light check reports about a chat database file.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ChatStoreStatus {
	/// Path checked.
	pub path: String,
	/// Schema version found in the file.
	pub schema_version: u32,
	/// Schema version this build creates.
	pub expected_schema_version: u32,
	/// The file has the expected version and room ownership and badge schema.
	pub ready: bool,
	/// The last committed chat revision, when the file is ready.
	pub commit_revision: Option<u64>,
}

/// How a room row projects a badge for the notification extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NativeChatBadgeKind {
	/// The host counts unread messages.
	HostDefault,
	/// The product declared an unread count.
	UnreadCount,
	/// The product declared an image badge, which adds no count.
	Image,
}

/// One room's persisted badge projection.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ChatRoomBadgeProjection {
	/// Product that hosts the room.
	pub product_id: ProductId,
	/// Room id within the product.
	pub room_id: String,
	/// Badge kind the preview declared.
	pub badge_kind: NativeChatBadgeKind,
	/// Declared count, when `badge_kind` is `UnreadCount`.
	pub badge_count: u32,
	/// Unread incoming display messages stored for the room.
	pub unread_messages: u32,
	/// What the room adds to the app badge.
	pub contribution: u32,
}

/// Badge projection of the room rows the store owns.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ChatBadgeProjection {
	/// Sum of every room's contribution.
	pub total: u64,
	/// Per-room contributions.
	pub rooms: Vec<ChatRoomBadgeProjection>,
}

/// One earlier revision of a message: the body an edit replaced.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NativeChatRevision {
	/// The body that was replaced.
	pub body: ChatMessageBody,
	/// The edit mark the message had before the edit that replaced it.
	pub edited_at: Option<u64>,
}

/// One stored message, as native readers need it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NativeChatMessage {
	/// Id the store keeps the message under.
	pub stored_id: String,
	/// Id the product knows the message by.
	pub message_id: String,
	/// Room the message belongs to.
	pub room_id: String,
	/// Who wrote the message.
	pub author: ChatMessageAuthor,
	/// The origin participant the product sent.
	pub origin: ChatMessageOrigin,
	/// Milliseconds since the Unix epoch.
	pub timestamp: u64,
	/// What the message says.
	pub body: ChatMessageBody,
	/// Where the message is on its way.
	pub status: ChatMessageStatus,
	/// Stored id of the quoted message, when it replies.
	pub reply_to: Option<String>,
	/// Product-visible id of the quoted message, when it replies.
	pub reply_to_message_id: Option<String>,
	/// Milliseconds since the Unix epoch of the last edit.
	pub edited_at: Option<u64>,
	/// `true`: the message is the welcome message of a chat request.
	pub request: bool,
	/// Local display order of the room; larger is newer.
	pub order: i64,
	/// The user has not seen this message yet.
	pub unread: bool,
	/// Reactions, one summary per emoji.
	pub reactions: Vec<ChatReactionSummary>,
	/// The single earlier revision kept for an edited message.
	pub revision: Option<NativeChatRevision>,
	/// What the outbox of the signed-in account says of a message of the user
	/// the product does not have yet: on its way, or failed and what the user
	/// can do about it. `None` for every other message.
	#[uniffi(default)]
	pub outbox: Option<ChatOutboxStatus>,
}

/// One product room as native readers draw it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NativeChatRoom {
	/// Product that hosts the room.
	pub product_id: ProductId,
	/// Room id within the product.
	pub room_id: String,
	/// Display name.
	pub name: String,
	/// Description shown in the room header.
	pub description: Option<String>,
	/// Room icon.
	pub icon: Option<ImageSource>,
	/// Text shown while the room has no messages.
	pub placeholder: Option<String>,
	/// What the room shows below its messages.
	pub footer: ChatRoomFooter,
	/// Room configuration, decoded from the stored SCALE bytes.
	pub config: ChatRoomConfig,
	/// Raw stored configuration bytes, when the product declared one.
	pub stored_config: Option<Vec<u8>>,
	/// Number of configuration changes stored for the room.
	pub config_generation: u32,
	/// Stored preview bytes: version byte `3`, then SCALE `ChatRoomPreview`.
	pub stored_preview: Option<Vec<u8>>,
	/// Persisted badge kind.
	pub badge_kind: NativeChatBadgeKind,
	/// Persisted badge count.
	pub badge_count: u32,
	/// Messages of the room the user has not seen.
	pub unseen_count: u32,
	/// The host holds a reaction of another participant the user has not seen.
	pub unseen_reaction: bool,
	/// The newest display message, when the room holds one.
	pub last_message: Option<ChatPreviewMessage>,
	/// Stored id of the newest display message.
	pub last_message_stored_id: Option<String>,
	/// Local order of the newest display message.
	pub last_message_order: Option<i64>,
	/// Timestamp of the newest display message.
	pub last_message_timestamp: Option<u64>,
	/// The single earlier revision of the newest display message, when any.
	pub last_revision: Option<NativeChatRevision>,
	/// Milliseconds since the Unix epoch when the room was first stored.
	pub created_at: u64,
	/// Milliseconds since the Unix epoch of the last room change.
	pub updated_at: u64,
}

/// What a mark-seen call changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct NativeChatSeenOutcome {
	/// Messages marked seen.
	pub messages: u32,
	/// Reaction rows marked seen.
	pub reactions: u32,
	/// Chat commit revision after the call.
	pub commit_revision: u64,
}

/// How the product hears of a message the user wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NativeChatSendRoute {
	/// The host sends the message to the product itself, as a `MessagePosted`
	/// chat action. The room did not register for user actions.
	MessagePosted,
	/// The core sends the message to the product as a user action. The host
	/// sends nothing itself.
	UserAction,
}

/// A message of the user as the store kept it, and how the product hears of
/// it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NativeChatSentMessage {
	/// The stored message. Its status is `Preparing` until the product takes
	/// a message the core sends as a user action.
	pub message: NativeChatMessage,
	/// Who tells the product. The store decides it in the transaction that
	/// keeps the message, so exactly one of them does.
	pub route: NativeChatSendRoute,
}

/// What the user did that the product of a room refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NativeChatRefusedAction {
	/// A message the user sent, now marked failed.
	Message,
	/// An edit, now undone.
	Edit,
	/// A reaction placed or removed, now undone.
	Reaction,
	/// A delete of a message of the user in a room whose product keeps its
	/// messages. The message stays.
	Delete,
}

/// A refusal of the product to show the user of the room while it is open.
///
/// Its `reason` can quote what the user wrote: show it, never log it.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct NativeChatRefusal {
	/// The message the refused action was about.
	pub message_id: String,
	/// What the user did.
	pub action: NativeChatRefusedAction,
	/// The reason the product gave, already cut to a length a notice holds.
	/// `None` when it gave none.
	pub reason: Option<String>,
}

/// One stored reaction of a message in an imported room.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImportedChatReaction {
	/// The participant that reacted: `"user"` for the host's user, otherwise
	/// the id the host kept for the other participant.
	pub participant_id: String,
	/// The emoji, as stored.
	pub emoji: String,
	/// The user has seen the reaction.
	pub seen: bool,
}

/// One message of an imported product room.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImportedChatMessage {
	/// The exact message id the native store keeps. The store keeps it
	/// verbatim, and the product sees the same id on the wire.
	pub message_id: String,
	/// Who wrote the message.
	pub author: ChatMessageAuthor,
	/// The participant the host shows as its origin.
	pub origin_participant_id: String,
	/// Milliseconds since the Unix epoch.
	pub timestamp: u64,
	/// The message body. Only text and custom bodies can be imported.
	pub body: ChatMessageBody,
	/// The message status.
	pub status: ChatMessageStatus,
	/// The exact id of the message this one replies to, in the same room.
	pub reply_to: Option<String>,
	/// Milliseconds since the Unix epoch of the last edit, when edited.
	pub edited_at: Option<u64>,
	/// The revision the last edit replaced, when the message was edited.
	///
	/// It holds what the store keeps after its own edit: the text or custom
	/// body before the last edit, and the edit mark that body had, no later
	/// than `edited_at`. A revision without `edited_at` is refused. Older
	/// revisions are not imported.
	pub revision: Option<NativeChatRevision>,
	/// Native display order in the room; smaller is older.
	pub order: i64,
	/// The user has not seen this message yet.
	pub unread: bool,
	/// Reactions stored under the message.
	pub reactions: Vec<ImportedChatReaction>,
}

/// One existing native product room and its history, read for the move into
/// the chat store.
///
/// The host reads the room out of its native store and calls
/// [`NativeChatStore::import_product_room`] once per room. The import stores
/// the room only if it is absent and records that the room was imported, so a
/// retry, a later product delete, or a restart never imports the legacy rows
/// again.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImportedProductRoom {
	/// Product that hosts the room.
	pub product_id: ProductId,
	/// Exact room id the native store keeps.
	pub room_id: String,
	/// Display name the native room shows.
	pub name: String,
	/// Room icon, when the host has one in an image source the store keeps.
	pub icon: Option<ImageSource>,
	/// What the room shows below its messages.
	pub footer: ChatRoomFooter,
	/// Milliseconds since the Unix epoch when the native room was created.
	pub created_at: u64,
	/// Every display message of the room, in any order; the import keeps
	/// their native `order` inside the room.
	pub messages: Vec<ImportedChatMessage>,
}

/// What an import of one product room did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ChatImportOutcome {
	/// The room and its history were stored.
	Imported,
	/// The room was imported before. Nothing changed, including when the room
	/// has since been deleted.
	AlreadyImported,
}

/// Which storage owns a room that came from the legacy native product-room
/// tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LegacyRoomOwnership {
	/// The store has no record of this legacy room yet.
	Unknown,
	/// The room was imported, or was already created in the store. The Rust
	/// store owns it, including a tombstone after a delete.
	Imported,
	/// The import could not keep the legacy room. The native tables keep it
	/// and the store refuses to create or write a Rust copy of it.
	Blocked,
	/// The import failed transiently. The native tables keep the room read-only
	/// and a later launch may import it again.
	Pending,
}

/// Hears the refusals of one room.
#[uniffi::export(foreign)]
pub trait NativeChatRefusalObserver: Send + Sync {
	/// The product refused something the user did in the room.
	fn on_refusal(&self, refusal: NativeChatRefusal);
}

/// A native reader of the latest committed chat state.
///
/// Updates are invalidations, not a log of individual writes.
#[uniffi::export(foreign)]
pub trait NativeChatRevisionObserver: Send + Sync {
	/// Refresh from the store, including on the first emission.
	fn on_revision(&self, revision: u64);
	/// The database closed and observation ended.
	fn on_complete(&self);
	/// Observation ended because the store could not read its revision.
	fn on_error(&self, error: ChatStoreError);
}

/// Handle to the app-owned chat store, for native readers and writers.
#[derive(uniffi::Object)]
pub struct NativeChatStore {
	store: Arc<SqliteChatStore>,
	revisions: Mutex<Weak<RevisionWatch>>,
}

/// Open or create the chat database at `path`, applying its migrations. The
/// app calls this once for its own process; light readers never migrate.
///
/// A message of the user still `Preparing` that the outbox does not hold was
/// on its way to the product when the app last stopped, and nothing sends it
/// any more, so the store marks it `Failed` here. A message the outbox holds
/// goes again.
#[uniffi::export]
pub fn open_chat_store(path: String) -> Result<Arc<NativeChatStore>, ChatStoreError> {
	native::open_chat_store(path)
}

/// Check the chat database at `path` without migrating it or booting the
/// runtime. A notification extension uses this before reading.
#[uniffi::export]
pub fn check_chat_store(path: String) -> Result<ChatStoreStatus, ChatStoreError> {
	native::check_chat_store(path)
}

/// Project the app badge of the room rows in `path`, read-only. Fails with
/// `SchemaNotReady` until the app has opened and migrated the file.
#[uniffi::export]
pub fn chat_store_badge_projection(path: String) -> Result<ChatBadgeProjection, ChatStoreError> {
	native::chat_store_badge_projection(path)
}

#[uniffi::export]
impl NativeChatStore {
	/// Rooms of `product_id`, ordered by room id, with their declarations and
	/// last-message summaries.
	pub async fn list_rooms(
		&self,
		product_id: ProductId,
	) -> Result<Vec<NativeChatRoom>, ChatStoreError> {
		self.store.list_rooms(&product_id).await
	}

	/// One room of `product_id`, with its declarations and summary.
	pub async fn room(
		&self,
		product_id: ProductId,
		room_id: String,
	) -> Result<Option<NativeChatRoom>, ChatStoreError> {
		self.store.room(&product_id, &room_id).await
	}

	/// Messages of one room in local display order, after `after_order` when
	/// given, at most `limit` when given.
	pub async fn messages(
		&self,
		product_id: ProductId,
		room_id: String,
		after_order: Option<i64>,
		limit: Option<u32>,
	) -> Result<Vec<NativeChatMessage>, ChatStoreError> {
		self.store.messages(&product_id, &room_id, after_order, limit).await
	}

	/// Insert a host-placed room if it is absent. Answers whether it inserted
	/// the room. A product's later `create_room` finds it and upgrades it.
	pub async fn place_room(
		&self,
		product_id: ProductId,
		room_id: String,
		name: String,
	) -> Result<bool, ChatStoreError> {
		self.store.place_room(&product_id, &room_id, &name).await
	}

	/// Store a message the user wrote. `message_id` is the host id, or a new
	/// one when `None`; `reply_to` is a stored id of the same room.
	///
	/// In a room registered for user actions, the message starts `Preparing`
	/// and the core sends it to the product. Otherwise it starts `Sent` and the
	/// host sends it as a `MessagePosted` action. The answer says which.
	pub async fn append_user_message(
		&self,
		product_id: ProductId,
		room_id: String,
		message_id: Option<String>,
		body: ChatMessageBody,
		reply_to: Option<String>,
		timestamp: Option<u64>,
	) -> Result<NativeChatSentMessage, ChatStoreError> {
		self.store
			.append_user_message(&product_id, &room_id, message_id, body, reply_to, timestamp)
			.await
	}

	/// Mark messages up to `through_order` (all when `None`) seen, and clear
	/// the unseen mark of their reactions. In a room registered for user
	/// actions, the core tells the product of each message of another
	/// participant that this call marks seen.
	pub async fn mark_room_seen(
		&self,
		product_id: ProductId,
		room_id: String,
		through_order: Option<i64>,
	) -> Result<NativeChatSeenOutcome, ChatStoreError> {
		self.store.mark_room_seen(&product_id, &room_id, through_order).await
	}

	/// Mark only the indicated messages and reactions seen, by product-visible id.
	/// An empty message list clears no unread messages. Deleted items are ignored.
	///
	/// In a room registered for user actions, the core tells the product of
	/// each message of another participant that this call marks seen.
	pub async fn mark_messages_seen(
		&self,
		product_id: ProductId,
		room_id: String,
		message_ids: Vec<String>,
		reaction_message_ids: Vec<String>,
	) -> Result<NativeChatSeenOutcome, ChatStoreError> {
		self.store
			.mark_messages_seen(&product_id, &room_id, message_ids, reaction_message_ids)
			.await
	}

	/// Find messages of `product_id` whose searchable text contains `query`,
	/// newest first.
	pub async fn search_messages(
		&self,
		product_id: ProductId,
		query: String,
		limit: u32,
	) -> Result<Vec<NativeChatMessage>, ChatStoreError> {
		self.store.search_messages(&product_id, &query, limit).await
	}

	/// Delete a product room with its messages, reactions, revisions and
	/// declarations. Answers whether the room existed; a missing room is not
	/// an error. Only the product that hosts the room is changed.
	pub async fn delete_room(
		&self,
		product_id: ProductId,
		room_id: String,
	) -> Result<bool, ChatStoreError> {
		self.store.delete_room(&product_id, &room_id).await
	}

	/// Checkpoint the WAL and close every connection, so the file and its
	/// sidecars can be removed for a reset. Named `close_database` because
	/// Kotlin's UniFFI objects already implement `AutoCloseable.close`.
	pub async fn close_database(&self) -> Result<(), ChatStoreError> {
		self.store.close().await
	}

	/// The chat database's monotonic commit revision.
	pub async fn commit_revision(&self) -> Result<u64, ChatStoreError> {
		self.store.commit_revision().await
	}

	/// Observe the current revision and subsequent commits through this handle.
	///
	/// Readers share one database observation until the last subscription is
	/// cancelled. Bursts can coalesce. Writes from another process do not wake it.
	/// Retain the subscription to receive callbacks on the native executor.
	/// After an error, subscribe again for a fresh query. Fails if the executor
	/// cannot start.
	///
	/// # Panics
	/// Panics if another thread panicked while setting up the shared observation.
	pub fn observe_revisions(
		&self,
		observer: Arc<dyn NativeChatRevisionObserver>,
	) -> Result<Arc<NativeSubscription>, ChatStoreError> {
		native::observe_revisions(self, observer)
	}

	/// Badge projection of the rooms in this store.
	pub async fn badge_projection(&self) -> Result<ChatBadgeProjection, ChatStoreError> {
		self.store.badge_projection().await
	}

	/// Tell `observer` of each refusal of the product of `room_id` from now
	/// on, while the user has the room open. Refusals made before this call,
	/// or that a later change of the user replaced, never arrive. Cancel the
	/// subscription when the room closes. Fails if the executor cannot start.
	pub fn observe_refusals(
		&self,
		product_id: ProductId,
		room_id: String,
		observer: Arc<dyn NativeChatRefusalObserver>,
	) -> Result<Arc<NativeSubscription>, ChatStoreError> {
		native::observe_refusals(self, product_id, room_id, observer)
	}

	/// Open the screen of a room whose product keeps its messages, and show
	/// `observer` its window: the page kept from the last open at once, then
	/// the newest page the product gives. The host keeps none of these
	/// messages in its database. Close the room when the screen goes.
	///
	/// Fails with `UnknownRoom` for a room the product does not host,
	/// `HostStoredRoom` for a room whose messages the host stores, and
	/// `NotConfigured` until the runtime reaches the products of this store.
	pub async fn open_product_room(
		&self,
		product_id: ProductId,
		room_id: String,
		observer: Arc<dyn NativeProductRoomObserver>,
	) -> Result<Arc<NativeProductRoom>, ChatStoreError> {
		let key = ProductRoomKey { product_id, room_id };
		product_rooms::open_product_room(&self.store, key, observer).await
	}

	/// Import one existing native product room with its history into the
	/// store, in one transaction.
	///
	/// The first call for a room stores the room, its messages and their
	/// reactions, and records the import. Every later call for the same room
	/// answers [`ChatImportOutcome::AlreadyImported`] and changes nothing,
	/// even after the room was deleted, so legacy rows cannot resurface. The
	/// call fails and stores nothing when the room already exists in the
	/// store, a message id is already stored anywhere, or the room holds
	/// data the import cannot keep faithfully. It never replaces existing
	/// data.
	pub async fn import_product_room(
		&self,
		room: ImportedProductRoom,
	) -> Result<ChatImportOutcome, ChatStoreError> {
		self.store.import_product_room(room).await
	}

	/// Which storage owns a legacy native product room, if the store knows it.
	pub async fn legacy_room_ownership(
		&self,
		product_id: ProductId,
		room_id: String,
	) -> Result<LegacyRoomOwnership, ChatStoreError> {
		self.store.legacy_room_ownership(&product_id, &room_id).await
	}

	/// Keep a failed legacy room in native storage. The store then refuses to
	/// create or write a room with the same product and room id.
	pub async fn block_legacy_room(
		&self,
		product_id: ProductId,
		room_id: String,
	) -> Result<(), ChatStoreError> {
		self.store.block_legacy_room(&product_id, &room_id).await
	}

	/// Mark a legacy room whose import failed transiently as pending retry.
	/// Native storage keeps it read-only and the store refuses to create a Rust
	/// copy until a later launch imports it.
	pub async fn mark_legacy_room_pending(
		&self,
		product_id: ProductId,
		room_id: String,
	) -> Result<(), ChatStoreError> {
		self.store.mark_legacy_room_pending(&product_id, &room_id).await
	}

	/// Edit a text message the user wrote in a product room. In a room
	/// registered for user actions, the core sends the edit to the product,
	/// and undoes it when the product refuses it.
	pub async fn edit_user_message(
		&self,
		product_id: ProductId,
		room_id: String,
		message_id: String,
		text: String,
		edited_at: Option<u64>,
	) -> Result<NativeChatMessage, ChatStoreError> {
		self.store
			.edit_user_message(
				&product_id,
				&room_id,
				&message_id,
				ChatMessageBody::Text { text },
				edited_at,
			)
			.await
	}

	/// Place the user's reaction on a message of a product room. In a room
	/// registered for user actions, the core sends it to the product, and
	/// removes it when the product refuses it.
	pub async fn place_user_reaction(
		&self,
		product_id: ProductId,
		room_id: String,
		message_id: String,
		emoji: String,
	) -> Result<(), ChatStoreError> {
		self.store.place_user_reaction(&product_id, &room_id, &message_id, &emoji).await
	}

	/// Remove the user's reaction from a message of a product room. In a room
	/// registered for user actions, the core sends the removal to the
	/// product, and places the reaction again when the product refuses it.
	pub async fn remove_user_reaction(
		&self,
		product_id: ProductId,
		room_id: String,
		message_id: String,
		emoji: String,
	) -> Result<(), ChatStoreError> {
		self.store
			.remove_user_reaction(&product_id, &room_id, &message_id, &emoji)
			.await
	}

	/// Send a failed message of the user again under its id, when its
	/// outbox status says it is `retryable`. Answers whether it goes again.
	/// It shows `Preparing` until the product has it.
	///
	/// Only the signed-in account's messages go again: with no account signed
	/// in, it answers `false`.
	pub async fn retry_outbox_message(
		&self,
		product_id: ProductId,
		room_id: String,
		message_id: String,
	) -> Result<bool, ChatStoreError> {
		self.store
			.act_on_failure(product_id, room_id, message_id, outbox::FailureAction::Retry)
			.await
	}

	/// Send stale text as a new message on the current room's terms.
	///
	/// Uses the latest text, without a quote. The new message replaces the
	/// failed one atomically. Returns false for another account, a message
	/// that is no longer stale or a body other than text.
	pub async fn resend_stale_text(
		&self,
		product_id: ProductId,
		room_id: String,
		message_id: String,
	) -> Result<bool, ChatStoreError> {
		self.store
			.act_on_failure(product_id, room_id, message_id, outbox::FailureAction::SendAsNew)
			.await
	}

	/// Drop a failed message of the user: the user gave it up. Answers
	/// whether it was dropped. A message on its way stays. A product can still
	/// deliver a discarded message if its answer was lost.
	///
	/// Only the signed-in account's messages go: with no account signed in,
	/// it answers `false`.
	pub async fn discard_outbox_message(
		&self,
		product_id: ProductId,
		room_id: String,
		message_id: String,
	) -> Result<bool, ChatStoreError> {
		self.store
			.act_on_failure(product_id, room_id, message_id, outbox::FailureAction::Discard)
			.await
	}
}

struct RevisionWatch {
	latest: watch::Receiver<Option<Result<u64, ChatStoreError>>>,
	_observation: Arc<NativeSubscription>,
}

/// The core's owner of one dedicated chat database.
#[derive(Clone)]
pub struct SqliteChatStore {
	shared: Arc<Shared>,
	room_support: ChatHostRoomSupport,
	/// Only Worker handles expire on takeover. Native writes and verdicts
	/// on already sent actions use the shared store directly.
	worker_owner: Option<i64>,
	/// Held from a write that makes user actions until they are handed over,
	/// and while a verdict is written, so the core sees the actions in the
	/// order of their commits and a verdict sees every later action. The
	/// owned guard moves into the task that finishes a cancelled write.
	user_action_order: Arc<async_lock::Mutex<PendingUndos>>,
}

struct Shared {
	db: Db,
	/// The runtime the store hands its user actions to: the one that
	/// installed itself last, until it stops. Without one, no room takes the
	/// user-action route.
	routes: Mutex<ChatRoutes>,
	/// Claimed changes that have not reached a Worker call in this process.
	undispatched: Mutex<BTreeSet<i64>>,
	/// Who hears the refusals of each room while the user has it open.
	refusals: Mutex<Vec<RefusalSubscription>>,
}

/// Replace the sender and the product rooms together. A screen or feed
/// already in flight keeps its original hub, never the next owner's cache.
#[derive(Default)]
struct ChatRoutes {
	owner: Option<UserActionOwner>,
	outbox_session: Option<Weak<ChatOutboxSession>>,
	declarations: HashMap<ProductRoomKey, Weak<CancellationToken>>,
	/// The rooms whose product keeps their messages, in memory only.
	product_rooms: ProductRoomRoutes,
}

struct RefusalSubscription {
	product_id: ProductId,
	room_id: String,
	sender: mpsc::UnboundedSender<NativeChatRefusal>,
}

/// Takes each user action the store makes, in the order of the commits. It
/// hands back an action it cannot send, for the store to refuse.
pub type UserActionSink =
	Box<dyn Fn(PendingChatUserAction) -> Option<PendingChatUserAction> + Send + Sync>;

/// The runtime that receives the user actions of a store.
///
/// Its `id` marks the rooms it registered, so a registration ends with the
/// ownership that made it: a later runtime, or one in a later process, takes
/// a room's user actions only once its own Worker registers the room again.
struct UserActionOwner {
	id: i64,
	session: Arc<SessionState>,
	sink: UserActionSink,
	rooms: HashMap<ProductId, HashMap<String, RegisteredRoom>>,
}

/// A new connection can take over the same declaration. A new declaration
/// closes the channel, even when its room id and configuration are identical.
struct RegisteredRoom {
	config_generation: u32,
	worker: watch::Sender<Option<u64>>,
	preference_session: Option<CancellationToken>,
}

/// What a registration of a room for user actions did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserActionRegistration {
	/// The room takes the user-action route while its registrar owns the
	/// store and until the product declares the room again.
	Registered,
	/// The store holds no room of the product with this id.
	UnknownRoom,
	/// The registration does not hold: another runtime owns the store's
	/// user actions now, or none does, the Worker disconnected, or the
	/// product declared the room again while the registration waited.
	NotOwner,
}

struct RoomRow {
	room_id: String,
	chat_key: String,
	name: String,
	icon: Option<Vec<u8>>,
	description: Option<String>,
	placeholder: Option<String>,
	footer: Option<Vec<u8>>,
	config: Option<Vec<u8>>,
	config_generation: u32,
	preview: Option<Vec<u8>>,
	badge_kind: i64,
	badge_count: i64,
	created_at: u64,
	updated_at: u64,
	/// The ownership that registered the room for user actions, 0 when none.
	user_actions_owner: i64,
}

struct MessageRow {
	stored_id: String,
	chat_key: String,
	room_id: String,
	author: i64,
	origin_participant_id: String,
	timestamp: u64,
	body: Vec<u8>,
	status: i64,
	reply_to: Option<String>,
	edited_at: Option<u64>,
	request: bool,
	unread: bool,
	order_seq: i64,
	revision_body: Option<Vec<u8>>,
	revision_edited_at: Option<u64>,
	reply_to_pending: Option<String>,
}

impl SqliteChatStore {
	fn observe_revisions(
		&self,
	) -> futures::stream::BoxStream<'static, Result<u64, crate::store::DbError>> {
		database::observe_revisions(self)
	}

	fn lock_routes(&self) -> std::sync::MutexGuard<'_, ChatRoutes> {
		self.shared.routes.lock().expect("chat user action owner lock poisoned")
	}

	/// The ownership a room must have registered under to take the
	/// user-action route now.
	fn user_action_owner(&self) -> Option<i64> {
		self.lock_routes().owner.as_ref().map(|owner| owner.id)
	}

	async fn write<T, F>(&self, f: F) -> Result<T, ChatStoreError>
	where
		F: FnOnce(&Connection) -> Result<T, ChatStoreError> + Send + 'static,
		T: Send + 'static,
	{
		database::write(self, f).await
	}

	fn action_origin(&self, product: &ProductId, room: &str) -> Option<UserActionOrigin> {
		UserActionOrigin::capture(self, Some((product, room)))
	}

	async fn read<T, F>(&self, f: F) -> Result<T, ChatStoreError>
	where
		F: FnOnce(&Connection) -> Result<T, ChatStoreError> + Send + 'static,
		T: Send + 'static,
	{
		self.shared.db.read_interactive(f).await
	}
}

#[cfg(test)]
mod tests;
