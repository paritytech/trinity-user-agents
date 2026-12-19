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

mod migration;
mod outbox;
mod product_rooms;

use core::{fmt, future::Future};
use std::{
	collections::{BTreeMap, BTreeSet, HashMap},
	path::Path,
	str::FromStr,
	sync::{Arc, Mutex, Weak},
};

use futures::{
	FutureExt,
	channel::{mpsc, oneshot},
	future::{self, BoxFuture},
	stream::{self, BoxStream, StreamExt},
};
use parity_scale_codec::{DecodeAll, Encode};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use tokio::sync::watch;
use truapi::latest::{
	ChatBotRegistrationStatus, ChatFeedUpdate, ChatIconChange, ChatMessage, ChatMessageBody,
	ChatMessageContent, ChatMessageOrigin, ChatMessageStatus, ChatPreviewMessage,
	ChatReactionSummary, ChatRoom, ChatRoomBadge, ChatRoomConfig, ChatRoomFooter, ChatRoomPreview,
	ChatRoomRegistrationStatus, ChatUserAction, GenericError, HostChatCreateRoomError,
	HostChatCreateRoomRequest, HostChatDeleteRoomRequest, HostChatListSubscribeItem,
	HostChatPostMessageError, HostChatPostMessageRequest, HostChatPostMessageResponse,
	HostChatRegisterBotError, HostChatRegisterBotRequest, HostChatRegisterBotResponse,
	HostChatSetRoomFooterRequest, HostChatSetRoomMetadataRequest, HostChatSetRoomPreviewRequest,
	HostChatUpdateFeedError, HostChatUpdateFeedRequest, ImageSource, ProductChatUserActionRequest,
};

use crate::{
	CancellationToken, NativeSubscription, ProductId, Spawner,
	host_internal::chat_store::{ProductRequestOrigin, UserActionStore},
	host_logic::{
		chat_rooms::{
			ChatFeedDecision, ChatFeedMatches, ChatFeedRead, ChatFeedRoomSnapshot, ChatFeedWrite,
			ChatHostRoomSupport, ChatMessageAuthor, ChatOutboxStatus, ChatRoomConfigDecision,
			ChatStoredMessage, ChatUserActionVerdict, ProductReason, chat_feed_decision,
			chat_product_message_id, chat_room_config_decision, chat_status_advances,
			chat_stored_message_id, decode_chat_room_config, encode_chat_room_preview,
			prepare_chat_feed_update,
		},
		session::SessionState,
	},
	platform::{
		ChatFeedOutcome, ChatPlatform, ChatRoomChangeOutcome, ChatRoomState, ProductContext,
	},
	store::{Db, DbConfig, DbError, DbLocation},
	unix_time::current_unix_millis,
};

use product_rooms::{ProductRoomEvent, ProductRoomKey};
pub use product_rooms::{
	NativeProductRoom, NativeProductRoomActionOutcome, NativeProductRoomEdge,
	NativeProductRoomMessage, NativeProductRoomObserver, NativeProductRoomPage,
	NativeProductRoomReactions, NativeProductRoomReadiness, NativeProductRoomWindow,
	ProductRoomActionAnswer, ProductRoomHub, ProductRoomLink, ProductRoomPageAnswer,
	ProductRoomReactionsAnswer, ProductRoomRoutes,
};

pub use migration::CHAT_SCHEMA_VERSION;
pub use outbox::{
	ChatOutboxNext, ChatOutboxRoom, ChatOutboxSession, FailureAction, OutboxDispatch, OutboxSender,
};

/// The native hosts page product rooms but do not show who reacted.
const CHAT_HOST_SUPPORT: ChatHostRoomSupport =
	ChatHostRoomSupport { product_source: true, reaction_details: false };

const BUSY_TIMEOUT: core::time::Duration = core::time::Duration::from_secs(5);

/// Why a chat store operation failed.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum ChatStoreError {
	/// The chat database could not be opened or read.
	#[error("chat database: {reason}")]
	Database {
		/// Why the database operation failed.
		reason: String,
	},
	/// The host configured no chat database.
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

impl From<DbError> for ChatStoreError {
	fn from(error: DbError) -> Self {
		Self::Database { reason: error.to_string() }
	}
}

impl From<rusqlite::Error> for ChatStoreError {
	fn from(error: rusqlite::Error) -> Self {
		Self::Database { reason: error.to_string() }
	}
}

impl From<async_sqlite::Error> for ChatStoreError {
	fn from(error: async_sqlite::Error) -> Self {
		Self::Database { reason: error.to_string() }
	}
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

impl fmt::Debug for NativeChatRefusal {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("NativeChatRefusal")
			.field("message_id", &self.message_id)
			.field("action", &self.action)
			.field("reason", &self.reason.as_ref().map(|_| ".."))
			.finish()
	}
}

/// Hears the refusals of one room.
#[uniffi::export(foreign)]
pub trait NativeChatRefusalObserver: Send + Sync {
	/// The product refused something the user did in the room.
	fn on_refusal(&self, refusal: NativeChatRefusal);
}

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

impl UserActionOrigin {
	fn is_current(&self, store: &SqliteChatStore) -> bool {
		store.owns_user_actions(self.owner) && self.session.is_some() && !self.expired()
	}

	fn expired(&self) -> bool {
		self.session.as_ref().is_some_and(CancellationToken::is_cancelled) ||
			self.worker.as_ref().is_some_and(|worker| worker.has_changed().is_err())
	}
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
	RevertEdit { message: ActedMessage, edited_at: u64, previous: StoredRevision },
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

/// The body, edit mark and earlier revision of a message before an edit.
#[derive(Debug, Clone, Encode, parity_scale_codec::Decode)]
struct StoredRevision {
	body: Vec<u8>,
	edited_at: Option<u64>,
	revision_body: Option<Vec<u8>>,
	revision_edited_at: Option<u64>,
}

impl ChatActionUndo {
	/// What the action changes: the body of a message for an edit, one emoji
	/// of the user on a message for a reaction. A later action with the same
	/// target decides the state an undo of this one returns to.
	fn target(&self) -> Option<(&ActedMessage, Option<&str>)> {
		match self {
			ChatActionUndo::RevertEdit { message, .. } => Some((message, None)),
			ChatActionUndo::RemoveReaction { message, emoji } |
			ChatActionUndo::RestoreReaction { message, emoji } => Some((message, Some(emoji.as_str()))),
			ChatActionUndo::FailMessage { .. } | ChatActionUndo::Nothing => None,
		}
	}

	/// Take over the undo of `refused`, an earlier action with the same
	/// target that the product refused, so that undoing this action returns
	/// to the state before `refused`. Answers whether the targets matched.
	fn inherit_undo(&mut self, refused: &Self) -> bool {
		if refused.target().is_none() || refused.target() != self.target() {
			return false;
		}
		*self = match (&*self, refused) {
			(
				ChatActionUndo::RevertEdit { message, edited_at, .. },
				ChatActionUndo::RevertEdit { previous, .. },
			) => ChatActionUndo::RevertEdit {
				message: message.clone(),
				edited_at: *edited_at,
				previous: previous.clone(),
			},
			(_, earlier) => earlier.clone(),
		};
		true
	}
}

impl PendingChatUserAction {
	/// The signing session the user acted in, absent if signed out.
	pub fn session(&self) -> Option<&CancellationToken> {
		self.origin.as_ref()?.session.as_ref()
	}

	/// The name of the action, for the log, which never holds what the user
	/// wrote.
	pub fn kind(&self) -> &'static str {
		match &self.request.action {
			ChatUserAction::NewMessage { .. } => "NewMessage",
			ChatUserAction::EditMessage { .. } => "EditMessage",
			ChatUserAction::ReactionPlaced { .. } => "ReactionPlaced",
			ChatUserAction::ReactionRemoved { .. } => "ReactionRemoved",
			ChatUserAction::Seen { .. } => "Seen",
			_ => "Other",
		}
	}
}

/// Edits and reactions in commit order, including actions already sent by a
/// runtime another one replaced. Dropping the action expires its ticket.
#[derive(Default)]
struct PendingUndos(Vec<(Weak<UserActionOrigin>, ChatActionUndo)>);

impl PendingUndos {
	/// Direct edits and reactions on accepted messages have no durable entry.
	/// Hide their optimistic rows from a replacement session until settlement.
	/// Keep the ordering guard through the read so another optimistic write
	/// cannot commit between collecting these orders and selecting the rows.
	fn visibility(&self, store: &SqliteChatStore) -> String {
		let hidden: Vec<String> = self
			.0
			.iter()
			.filter_map(|(ticket, undo)| {
				let (message, _) = undo.target()?;
				(!ticket.upgrade()?.is_current(store)).then(|| message.order.to_string())
			})
			.collect();
		if hidden.is_empty() {
			VISIBLE_TO_ACCOUNT.to_owned()
		} else {
			format!("{VISIBLE_TO_ACCOUNT} AND order_seq NOT IN ({})", hidden.join(","))
		}
	}

	fn track(&mut self, mut action: PendingChatUserAction) -> Option<PendingChatUserAction> {
		let PendingUndo::Direct(undo) = action.undo else {
			unreachable!("only the store tracks newly committed actions");
		};
		if undo.target().is_none() {
			action.undo = PendingUndo::Direct(undo);
			return Some(action);
		}
		self.0.retain(|(ticket, _)| ticket.strong_count() != 0);
		let Some(origin) = &action.origin else {
			// A local change between owners is final, not a missing verdict.
			self.0.retain(|(_, prior)| prior.target() != undo.target());
			return None;
		};
		let ticket = Arc::new(origin.clone());
		self.0.push((Arc::downgrade(&ticket), undo));
		action.undo = PendingUndo::Tracked(ticket);
		Some(action)
	}

	fn settle(&mut self, pending: PendingUndo, verdict: &ChatUserActionVerdict) -> ChatActionUndo {
		let ticket = match pending {
			PendingUndo::Direct(undo) => return undo,
			PendingUndo::Tracked(ticket) => Arc::downgrade(&ticket),
		};
		let Some(index) = self.0.iter().position(|(key, _)| key.ptr_eq(&ticket)) else {
			return ChatActionUndo::Nothing;
		};
		let (_, undo) = self.0.remove(index);
		let (earlier, later) = self.0.split_at_mut(index);
		if matches!(verdict, ChatUserActionVerdict::Refused { .. }) {
			if later
				.iter_mut()
				.any(|(key, next)| key.strong_count() != 0 && next.inherit_undo(&undo))
			{
				return ChatActionUndo::Nothing;
			}
		} else {
			// A late refusal cannot undo a newer change the product took.
			for (_, prior) in earlier {
				if prior.target() == undo.target() {
					*prior = ChatActionUndo::Nothing;
				}
			}
		}
		undo
	}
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

/// Handle to the app-owned chat store, for native readers and writers.
#[derive(uniffi::Object)]
pub struct NativeChatStore {
	store: Arc<SqliteChatStore>,
	revisions: Mutex<Weak<RevisionWatch>>,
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

struct RevisionWatch {
	latest: watch::Receiver<Option<Result<u64, ChatStoreError>>>,
	_observation: Arc<NativeSubscription>,
}

impl RevisionWatch {
	fn start(store: &SqliteChatStore, spawner: &Spawner) -> Self {
		let (sender, latest) = watch::channel(None);
		let mut revisions = store.observe_revisions();
		let observation = spawner.spawn_observation(async move {
			while let Some(result) = revisions.next().await {
				match result {
					Ok(revision) => {
						sender.send_replace(Some(Ok(revision)));
					},
					Err(DbError::Closed) => break,
					Err(error) => {
						sender.send_replace(Some(Err(error.into())));
						break;
					},
				}
			}
		});
		Self { latest, _observation: observation }
	}

	async fn follow(self: Arc<Self>, observer: Arc<dyn NativeChatRevisionObserver>) {
		let mut updates = self.latest.clone();
		loop {
			let current = updates.borrow_and_update().clone();
			match current {
				Some(Ok(revision)) => observer.on_revision(revision),
				Some(Err(error)) => return observer.on_error(error),
				None => {},
			}
			if updates.changed().await.is_err() {
				return observer.on_complete();
			}
		}
	}
}

impl crate::host_internal::chat_store::NativeChatStoreExt for NativeChatStore {
	fn core(&self) -> Arc<SqliteChatStore> {
		Arc::clone(&self.store)
	}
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
	let store = futures::executor::block_on(async {
		let store = SqliteChatStore::open(Path::new(&path)).await?;
		store.fail_interrupted_sends().await?;
		Ok::<_, ChatStoreError>(store)
	})?;
	Ok(Arc::new(NativeChatStore { store: Arc::new(store), revisions: Mutex::default() }))
}

/// Check the chat database at `path` without migrating it or booting the
/// runtime. A notification extension uses this before reading.
#[uniffi::export]
pub fn check_chat_store(path: String) -> Result<ChatStoreStatus, ChatStoreError> {
	let conn = open_read_only(Path::new(&path))?;
	let schema_version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
	let ready = schema_version == CHAT_SCHEMA_VERSION;
	let commit_revision = if ready {
		validate_room_schema(&conn)?;
		some_commit_revision(&conn)?
	} else {
		None
	};
	Ok(ChatStoreStatus {
		path,
		schema_version,
		expected_schema_version: CHAT_SCHEMA_VERSION,
		ready,
		commit_revision,
	})
}

/// Project the app badge of the room rows in `path`, read-only. Fails with
/// `SchemaNotReady` until the app has opened and migrated the file.
#[uniffi::export]
pub fn chat_store_badge_projection(path: String) -> Result<ChatBadgeProjection, ChatStoreError> {
	let conn = open_read_only(Path::new(&path))?;
	let schema_version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
	if schema_version != CHAT_SCHEMA_VERSION {
		return Err(ChatStoreError::SchemaNotReady {
			found: schema_version,
			expected: CHAT_SCHEMA_VERSION,
		});
	}
	validate_room_schema(&conn)?;
	query_badge_projection(&conn)
}

fn validate_room_schema(conn: &Connection) -> Result<(), ChatStoreError> {
	// The version alone does not guarantee that readers can determine room ownership.
	conn.prepare(
		r#"SELECT retryable
		   FROM chat_legacy_room_blocks"#,
	)?;
	conn.prepare(
		r#"SELECT owner
		   FROM chat_legacy_room_ownership"#,
	)?;
	conn.prepare(
		r#"SELECT contribution
		   FROM chat_badge_contributions"#,
	)?;
	Ok(())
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
		let spawner = Spawner::shared_native()
			.map_err(|error| ChatStoreError::Database { reason: error.to_string() })?;
		let mut active = self.revisions.lock().expect("chat observation lock poisoned");
		let current = active.upgrade().filter(|watch| {
			watch.latest.has_changed().is_ok() && !matches!(*watch.latest.borrow(), Some(Err(_)))
		});
		let watch = current.unwrap_or_else(|| {
			let watch = Arc::new(RevisionWatch::start(&self.store, &spawner));
			*active = Arc::downgrade(&watch);
			watch
		});
		Ok(spawner.spawn_observation(watch.follow(observer)))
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
		let spawner = Spawner::shared_native()
			.map_err(|error| ChatStoreError::Database { reason: error.to_string() })?;
		let mut refusals = self.store.subscribe_refusals(&product_id, &room_id);
		Ok(spawner.spawn_observation(async move {
			while let Some(refusal) = refusals.next().await {
				observer.on_refusal(refusal);
			}
		}))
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
		self.store.open_product_room(&product_id, &room_id, observer).await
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

/// The core's owner of one dedicated chat database.
#[derive(Clone)]
pub struct SqliteChatStore {
	db: Db,
	room_support: ChatHostRoomSupport,
	subscriptions: Arc<Mutex<Vec<RoomSubscription>>>,
	/// The runtime the store hands its user actions to: the one that
	/// installed itself last, until it stops. Without one, no room takes the
	/// user-action route.
	routes: Arc<Mutex<ChatRoutes>>,
	/// Only Worker handles expire on takeover. Native writes and verdicts
	/// on already sent actions use the shared store directly.
	worker_owner: Option<i64>,
	/// Held from a write that makes user actions until they are handed over,
	/// and while a verdict is written, so the core sees the actions in the
	/// order of their commits and a verdict sees every later action.
	user_action_order: Arc<async_lock::Mutex<PendingUndos>>,
	/// Claimed changes that have not reached a Worker call in this process.
	undispatched: Arc<Mutex<BTreeSet<i64>>>,
	/// Who hears the refusals of each room while the user has it open.
	refusals: Arc<Mutex<Vec<RefusalSubscription>>>,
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

impl UserActionOwner {
	fn worker(&self, product: &ProductId, room: &str) -> Option<watch::Receiver<Option<u64>>> {
		Some(self.rooms.get(product)?.get(room)?.worker.subscribe())
	}

	fn preferred_worker(&self, product: &ProductId, room: &str, generation: u32) -> Option<u64> {
		let room = self.rooms.get(product)?.get(room)?;
		if room.config_generation != generation ||
			room.preference_session.as_ref().is_none_or(CancellationToken::is_cancelled)
		{
			return None;
		}
		*room.worker.borrow()
	}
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
	/// The runtime or Worker no longer owns this registration.
	NotOwner,
}

struct RoomSubscription {
	product_id: ProductId,
	sender: mpsc::UnboundedSender<Result<HostChatListSubscribeItem, GenericError>>,
}

impl SqliteChatStore {
	/// Open or create the chat database at `path` and run its migrations.
	pub async fn open(path: &Path) -> Result<Self, ChatStoreError> {
		let config = DbConfig {
			location: DbLocation::File(path.to_path_buf()),
			migrations: migration::chat_migrations,
			readers: 2,
		};
		let db = Db::open(config).await?;
		db.read_interactive(validate_room_schema).await?;
		Ok(Self {
			db,
			subscriptions: Arc::new(Mutex::new(Vec::new())),
			routes: Arc::default(),
			worker_owner: None,
			user_action_order: Arc::default(),
			undispatched: Arc::default(),
			refusals: Arc::new(Mutex::new(Vec::new())),
			room_support: CHAT_HOST_SUPPORT,
		})
	}

	/// The rooms of this store whose product keeps their messages.
	pub fn product_rooms(&self) -> Arc<ProductRoomHub> {
		let mut routes = self.lock_routes();
		if let Some(id) = self.worker_owner &&
			routes.owner.as_ref().is_none_or(|owner| owner.id != id)
		{
			return Arc::default();
		}
		routes.product_rooms.hub()
	}

	/// End a host's chat connections when it loses ownership of the store.
	///
	/// The token spans logins. An obsolete Worker cannot watch a new owner's token.
	pub fn owner_retired(&self) -> CancellationToken {
		let routes = self.lock_routes();
		if let Some(id) = self.worker_owner &&
			routes.owner.as_ref().is_none_or(|owner| owner.id != id)
		{
			let retired = CancellationToken::default();
			retired.cancel();
			return retired;
		}
		routes.product_rooms.retired().clone()
	}

	/// Accept rooms that ask this Rust host to show who reacted.
	///
	/// Opt in before sharing the store. This does not change which side
	/// stores messages or which configurations other hosts accept.
	#[must_use]
	pub fn with_reaction_details(mut self) -> Self {
		self.room_support.reaction_details = true;
		self
	}

	/// Open the screen of the room `room_id` of `product_id`, whose product
	/// keeps its messages, as [`NativeChatStore::open_product_room`] does, for
	/// a Rust host that holds the store itself.
	pub async fn open_product_room(
		&self,
		product_id: &ProductId,
		room_id: &str,
		observer: Arc<dyn NativeProductRoomObserver>,
	) -> Result<Arc<NativeProductRoom>, ChatStoreError> {
		let key = ProductRoomKey { product_id: product_id.clone(), room_id: room_id.to_owned() };
		product_rooms::open_product_room(self, key, observer).await
	}

	/// End a screen when its room is deleted or declared again.
	///
	/// Capture the declaration before reading the room. Reusing its id does
	/// not extend this lifetime, even if the configuration is identical.
	pub fn room_declaration_ended(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> BoxFuture<'static, ()> {
		let declaration = self.product_declaration(product_id, room_id);
		async move {
			declaration.cancelled().await;
		}
		.boxed()
	}

	/// The refusals of `room_id` of `product_id` from now on. A refusal made
	/// before this call, or after the receiver is dropped, never arrives.
	pub fn subscribe_refusals(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> mpsc::UnboundedReceiver<NativeChatRefusal> {
		let (sender, receiver) = mpsc::unbounded();
		let subscription = RefusalSubscription {
			product_id: product_id.clone(),
			room_id: room_id.to_owned(),
			sender,
		};
		self.refusals.lock().expect("chat refusals lock poisoned").push(subscription);
		receiver
	}

	fn publish_refusal(&self, product_id: &ProductId, room_id: &str, refusal: NativeChatRefusal) {
		self.refusals
			.lock()
			.expect("chat refusals lock poisoned")
			.retain(|subscription| {
				if subscription.product_id != *product_id || subscription.room_id != room_id {
					return !subscription.sender.is_closed();
				}
				subscription.sender.unbounded_send(refusal.clone()).is_ok()
			});
	}

	/// Hand every user action the store makes from now on to `sink`, and
	/// answer the id of this ownership. It replaces the owner before it: the
	/// host builds a new runtime to replace the old one, which must not keep
	/// the store from it. Rooms the earlier owner registered stop taking the
	/// user-action route until a Worker registers them with the new owner;
	/// actions already handed to the earlier owner stay with it, which sends
	/// none of them from now on.
	pub fn install_user_actions(
		&self,
		sink: UserActionSink,
		session: Arc<SessionState>,
		product_rooms: ProductRoomRoutes,
	) -> i64 {
		// Above 1, which no earlier registration holds, and fresh for each
		// ownership, also across processes.
		let id = i64::try_from(rand::random::<u64>() >> 2).unwrap_or(i64::MAX) + 2;
		let owner = UserActionOwner { id, session, sink, rooms: HashMap::new() };
		let routes = ChatRoutes { owner: Some(owner), product_rooms, ..ChatRoutes::default() };
		let previous = core::mem::replace(&mut *self.lock_routes(), routes);
		previous.product_rooms.retired().cancel();
		id
	}

	/// End the ownership `owner`, when it still holds the store. A later
	/// owner keeps the store.
	pub fn release_user_actions(&self, owner: i64) {
		let mut current = self.lock_routes();
		if current.owner.as_ref().is_none_or(|current| current.id != owner) {
			return;
		}
		let previous = core::mem::take(&mut *current);
		drop(current);
		previous.product_rooms.retired().cancel();
	}

	fn lock_routes(&self) -> std::sync::MutexGuard<'_, ChatRoutes> {
		self.routes.lock().expect("chat user action owner lock poisoned")
	}

	/// The ownership a room must have registered under to take the
	/// user-action route now.
	fn user_action_owner(&self) -> Option<i64> {
		self.lock_routes().owner.as_ref().map(|owner| owner.id)
	}

	/// Whether the ownership `owner` still holds the store's user actions.
	pub fn owns_user_actions(&self, owner: i64) -> bool {
		self.user_action_owner() == Some(owner)
	}

	/// A handle whose writes require `owner` to still hold the store.
	pub fn for_worker(&self, owner: i64) -> Self {
		Self { worker_owner: Some(owner), ..self.clone() }
	}

	/// Hand user actions the store made in a committed write to the owner
	/// that routed them. An action whose owner stopped or was replaced since
	/// went nowhere, so the store refuses it: a new message fails and an edit
	/// or a reaction is undone.
	async fn submit(&self, pending: &mut PendingUndos, actions: Vec<PendingChatUserAction>) {
		let unsent: Vec<PendingChatUserAction> = {
			let routes = self.lock_routes();
			actions
				.into_iter()
				.filter_map(|action| pending.track(action))
				.filter_map(|action| {
					let Some(current) = routes.owner.as_ref() else { return Some(action) };
					let Some(origin) = action.origin.as_ref() else { return Some(action) };
					if current.id != origin.owner {
						return Some(action);
					}
					(current.sink)(action)
				})
				.collect()
		};
		for action in unsent {
			let verdict = ChatUserActionVerdict::Refused {
				reason: "the runtime that took the room's user actions stopped",
				product_reason: None,
			};
			if let Err(error) = self.write_verdict(pending, action, verdict).await {
				tracing::warn!(%error, "the chat store did not refuse an unsent user action");
			}
		}
	}

	/// Checkpoint the WAL and close every connection.
	pub async fn close(&self) -> Result<(), ChatStoreError> {
		self.db.close().await?;
		Ok(())
	}

	async fn write<T, F>(&self, f: F) -> Result<T, ChatStoreError>
	where
		F: FnOnce(&Connection) -> Result<T, ChatStoreError> + Send + 'static,
		T: Send + 'static,
	{
		let worker = self.worker_owner.map(|owner| (self.clone(), owner));
		self.db
			.write_interactive(move |tx| {
				if worker.is_some_and(|(store, owner)| !store.owns_user_actions(owner)) {
					return Err(ChatStoreError::NotConfigured);
				}
				f(tx)
			})
			.await
	}

	/// SQLite can commit after the caller drops its future. Once the job starts,
	/// the core must finish the handoff even when nobody waits for the result.
	async fn complete_write<T: Send + 'static>(
		job: impl Future<Output = Result<T, ChatStoreError>> + Send + 'static,
	) -> Result<T, ChatStoreError> {
		let spawner = Spawner::shared_native()
			.map_err(|error| ChatStoreError::Database { reason: error.to_string() })?;
		let (deliver, result) = oneshot::channel();
		spawner.spawn(async move {
			if !deliver.is_canceled() {
				let _ = deliver.send(job.await);
			}
		});
		result.await.map_err(|_| ChatStoreError::Database {
			reason: "the chat write ended without a result".into(),
		})?
	}

	fn action_origin(&self, product: &ProductId, room: &str) -> Option<UserActionOrigin> {
		self.capture_origin(Some((product, room)))
	}

	fn capture_origin(&self, room: Option<(&ProductId, &str)>) -> Option<UserActionOrigin> {
		let routes = self.lock_routes();
		let owner = routes.owner.as_ref()?;
		Some(UserActionOrigin {
			owner: owner.id,
			session: owner.session.lifetime(),
			worker: room.and_then(|(product, room)| owner.worker(product, room)),
			outbox: routes.outbox_session.clone(),
		})
	}

	fn can_show(&self, origin: Option<&UserActionOrigin>, account: Option<[u8; 32]>) -> bool {
		self.signed_in_account() == account &&
			origin.is_none_or(|origin| origin.session.is_none() || origin.is_current(self))
	}

	/// Capture the session and declaration before any wait, but decide routing
	/// against the owner in the transaction.
	async fn write_user_action<T, F>(
		&self,
		product: &ProductId,
		room_id: &str,
		write: F,
	) -> Result<T, ChatStoreError>
	where
		F: FnOnce(
				&Connection,
				Option<UserActionOrigin>,
				ProductId,
				RoomRow,
			) -> Result<(T, Vec<PendingChatUserAction>), ChatStoreError>
			+ Send
			+ 'static,
		T: Send + 'static,
	{
		let mut origin = self.action_origin(product, room_id);
		let declaration = self.product_declaration(product, room_id);
		let mut order = self.user_action_order.lock_arc().await;
		if declaration.is_cancelled() {
			return Err(ChatStoreError::NotConfigured);
		}
		// Only a first registration can be picked up while waiting. Never
		// renew a captured declaration after it expires.
		if let Some(origin) = &mut origin && origin.worker.is_none() {
			origin.worker = self.lock_routes().owner.as_ref().and_then(|owner| owner.worker(product, room_id));
		}
		let product = product.clone();
		let room_id = room_id.to_owned();
		let store = self.clone();
		Self::complete_write(async move {
			let owner = store.clone();
			let (value, actions) = store
				.write(move |conn| {
					let current = owner.user_action_owner();
					if current != origin.as_ref().map(|origin| origin.owner) ||
						origin.as_ref().is_some_and(UserActionOrigin::expired)
					{
						return Err(ChatStoreError::NotConfigured);
					}
					let room = host_stored_room(conn, &product, &room_id)?;
					write(conn, origin, product, room)
				})
				.await?;
			store.submit(&mut order, actions).await;
			Ok(value)
		})
		.await
	}

	async fn read<T, F>(&self, f: F) -> Result<T, ChatStoreError>
	where
		F: FnOnce(&Connection) -> Result<T, ChatStoreError> + Send + 'static,
		T: Send + 'static,
	{
		self.db.read_interactive(f).await
	}

	/// The last committed chat revision.
	pub async fn commit_revision(&self) -> Result<u64, ChatStoreError> {
		self.read(commit_revision_in).await
	}

	/// Observe the current chat revision and later commits through this database handle.
	///
	/// The first poll subscribes before reading. Bursts can coalesce into one
	/// revision. Read failures yield an error; closing the database ends the stream.
	#[must_use = "poll the stream to subscribe to chat revisions"]
	pub fn observe_revisions(&self) -> BoxStream<'static, Result<u64, DbError>> {
		self.db.observe(COMMIT_REVISION, |statement| {
			statement.query_row([], |row| row.get::<_, i64>(0)).map(to_u64)
		})
	}

	/// Badge projection of this store's rooms.
	pub async fn badge_projection(&self) -> Result<ChatBadgeProjection, ChatStoreError> {
		self.read(query_badge_projection).await
	}

	/// Rooms of `product_id`, ordered by room id.
	pub async fn list_rooms(
		&self,
		product_id: &ProductId,
	) -> Result<Vec<NativeChatRoom>, ChatStoreError> {
		let product = product_id.clone();
		let origin = self.capture_origin(None);
		let account = self.signed_in_account();
		let pending = self.user_action_order.lock().await;
		let visible = pending.visibility(self);
		let rooms = self
			.read(move |conn| {
				let mut stmt = conn.prepare(&format!(
					"SELECT {ROOM_COLUMNS} FROM chat_rooms WHERE product_id = ?1 ORDER BY room_id"
				))?;
				let rooms = stmt
					.query_map(params![product.as_str()], room_from_row)?
					.collect::<Result<Vec<_>, _>>()?;
				rooms
					.iter()
					.map(|room| room_summary(conn, &product, room, account.as_ref(), &visible))
					.collect()
			})
			.await?;
		Ok(if self.can_show(origin.as_ref(), account) { rooms } else { Vec::new() })
	}

	/// One room of `product_id`.
	pub async fn room(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<Option<NativeChatRoom>, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let origin = self.capture_origin(None);
		let account = self.signed_in_account();
		let pending = self.user_action_order.lock().await;
		let visible = pending.visibility(self);
		let room = self
			.read(move |conn| {
				load_room(conn, &product, &room_id)?
					.map(|room| room_summary(conn, &product, &room, account.as_ref(), &visible))
					.transpose()
			})
			.await?;
		Ok(room.filter(|_| self.can_show(origin.as_ref(), account)))
	}

	/// Messages of one room in local display order. A message of the user the
	/// outbox of the signed-in account holds carries its outbox status.
	pub async fn messages(
		&self,
		product_id: &ProductId,
		room_id: &str,
		after_order: Option<i64>,
		limit: Option<u32>,
	) -> Result<Vec<NativeChatMessage>, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let origin = self.capture_origin(None);
		let account = self.signed_in_account();
		let pending = self.user_action_order.lock().await;
		let visible = pending.visibility(self);
		let messages = self
			.read(move |conn| {
				let Some(room) = load_room(conn, &product, &room_id)? else {
					return Ok(Vec::new());
				};
				let limit = limit.map(i64::from).unwrap_or(-1);
				let mut stmt = conn.prepare(&format!(
					r#"
						SELECT {MESSAGE_COLUMNS}
						FROM chat_messages
						WHERE {visible} AND chat_key = ?2 AND (?3 IS NULL OR order_seq > ?3)
						ORDER BY order_seq ASC
						LIMIT ?4
					"#
				))?;
				let rows = stmt
					.query_map(
						params![
							account.as_ref().map(|key| key.as_slice()),
							room.chat_key,
							after_order,
							limit,
						],
						message_row_from,
					)?
					.collect::<Result<Vec<_>, _>>()?;
				let statuses = match &account {
					Some(account) => outbox::stored_statuses(conn, account, &room.chat_key)?,
					None => BTreeMap::new(),
				};
				rows.iter()
					.map(|row| -> Result<NativeChatMessage, ChatStoreError> {
						let mut message = native_message_from_row(conn, row)?;
						if message.author == ChatMessageAuthor::User &&
							matches!(
								message.status,
								ChatMessageStatus::Preparing | ChatMessageStatus::Failed
							) {
							message.outbox =
								statuses.get(&(row.stored_id.clone(), row.order_seq)).cloned();
						}
						Ok(message)
					})
					.collect()
			})
			.await?;
		if !self.can_show(origin.as_ref(), account) {
			return Ok(Vec::new());
		}
		Ok(messages)
	}

	/// Insert a host-placed room if it is absent. Answers whether it inserted
	/// the room; a product's later `create_room` finds it and upgrades it.
	/// Current room subscribers are notified after an actual insertion.
	pub async fn place_room(
		&self,
		product_id: &ProductId,
		room_id: &str,
		name: &str,
	) -> Result<bool, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let name = name.to_owned();
		let inserted = self
			.write(move |conn| {
				if legacy_room_blocked(conn, &product, &room_id)?
					|| load_room(conn, &product, &room_id)?.is_some()
				{
					return Ok(false);
				}
				let now = to_i64(current_unix_millis());
				let chat_key = product_chat_key(&product, &room_id);
				let inserted = conn.execute(
					r#"INSERT INTO chat_rooms (
					       product_id, room_id, chat_key, name, icon, description, placeholder,
					       footer, config, config_generation, preview, badge_kind, badge_count,
					       created_at, updated_at
					   )
					   VALUES (?1, ?2, ?3, ?4, NULL, NULL, NULL, NULL, NULL, 0, NULL, 0, 0, ?5, ?5)
					   ON CONFLICT(product_id, room_id) DO NOTHING"#,
					params![product.as_str(), room_id, chat_key, name, now],
				)?;
				if inserted > 0 {
					bump_revision(conn)?;
					Ok(true)
				} else {
					Ok(false)
				}
			})
			.await?;
		if inserted {
			self.publish_room_list(product_id.clone()).await;
		}
		Ok(inserted)
	}

	/// Import one existing native product room in one write transaction.
	pub async fn import_product_room(
		&self,
		room: ImportedProductRoom,
	) -> Result<ChatImportOutcome, ChatStoreError> {
		let product_id = room.product_id.clone();
		let imported = self.write(move |conn| import_room_in(conn, room)).await?;
		if imported {
			self.publish_room_list(product_id).await;
			Ok(ChatImportOutcome::Imported)
		} else {
			Ok(ChatImportOutcome::AlreadyImported)
		}
	}

	/// Which storage owns a legacy native product room.
	pub async fn legacy_room_ownership(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<LegacyRoomOwnership, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.read(move |conn| {
			let imported: i64 =
				conn.query_row(ROOM_IMPORTED, params![product.as_str(), room_id], |row| {
					row.get(0)
				})?;
			if imported != 0 || load_room(conn, &product, &room_id)?.is_some() {
				return Ok(LegacyRoomOwnership::Imported);
			}
			match legacy_room_block_retryable(conn, &product, &room_id)? {
				Some(true) => Ok(LegacyRoomOwnership::Pending),
				Some(false) => Ok(LegacyRoomOwnership::Blocked),
				None => Ok(LegacyRoomOwnership::Unknown),
			}
		})
		.await
	}

	/// Keep a failed legacy room native. The store never creates a Rust copy
	/// of a blocked room and never imports it again.
	pub async fn block_legacy_room(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<(), ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.write(move |conn| {
			if legacy_room_imported_or_active(conn, &product, &room_id)? {
				return Ok(());
			}
			let existing = legacy_room_block_retryable(conn, &product, &room_id)?;
			let changed = match existing {
				Some(false) => false,
				Some(true) => {
					conn.execute(
						r#"UPDATE chat_legacy_room_blocks
						   SET retryable = 0, blocked_at = ?3
						   WHERE product_id = ?1 AND room_id = ?2"#,
						params![product.as_str(), room_id, to_i64(current_unix_millis())],
					)?;
					true
				},
				None => {
					conn.execute(
						r#"INSERT INTO chat_legacy_room_blocks (product_id, room_id, blocked_at, retryable)
						   VALUES (?1, ?2, ?3, 0)"#,
						params![product.as_str(), room_id, to_i64(current_unix_millis())],
					)?;
					true
				},
			};
			if changed {
				bump_revision(conn)?;
			}
			Ok(())
		})
		.await
	}

	/// Mark a legacy room with a transient import failure as pending retry.
	/// Native storage keeps ownership; a later import may still store it.
	pub async fn mark_legacy_room_pending(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<(), ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.write(move |conn| {
			if legacy_room_imported_or_active(conn, &product, &room_id)?
				|| legacy_room_block_retryable(conn, &product, &room_id)?.is_some()
			{
				return Ok(());
			}
			conn.execute(
				r#"INSERT INTO chat_legacy_room_blocks (product_id, room_id, blocked_at, retryable)
				   VALUES (?1, ?2, ?3, 1)"#,
				params![product.as_str(), room_id, to_i64(current_unix_millis())],
			)?;
			bump_revision(conn)?;
			Ok(())
		})
		.await
	}

	/// Edit a message the user wrote in a host-stored product room.
	pub async fn edit_user_message(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_id: &str,
		body: ChatMessageBody,
		edited_at: Option<u64>,
	) -> Result<NativeChatMessage, ChatStoreError> {
		let message_id = message_id.to_owned();
		self
			.write_user_action(product_id, room_id, move |conn, origin, product, room| {
				let stored_id = resolve_message_id(conn, &room.chat_key, &message_id)?;
				let current = load_message_row(conn, &room.chat_key, &stored_id)?
					.ok_or(ChatStoreError::UnknownMessage)?;
				if author_from_code(current.author)? != ChatMessageAuthor::User {
					return Err(ChatStoreError::InvalidData {
						reason: "only the user's message can be edited".into(),
					});
				}
				if !matches!(body, ChatMessageBody::Text { .. } | ChatMessageBody::RichText { .. }) {
					return Err(ChatStoreError::InvalidData {
						reason: "only text messages can be edited".into(),
					});
				}
				let (body_bytes, body_kind, searchable) = encode_body_parts(&body);
				let edited_at = edited_at.unwrap_or_else(current_unix_millis);
				conn.execute(
					EDIT_MESSAGE,
					params![
						current.body,
						current.edited_at.map(to_i64),
						body_bytes,
						body_kind,
						searchable,
						to_i64(edited_at),
						room.chat_key,
						stored_id,
					],
				)?;
				bump_revision(conn)?;
				let row = load_message_row(conn, &room.chat_key, &stored_id)?
					.ok_or(ChatStoreError::UnknownMessage)?;
				let action = ChatUserAction::EditMessage {
					message_id: chat_product_message_id(&room.chat_key, &stored_id),
					body,
				};
				let undo = ChatActionUndo::RevertEdit {
					message: ActedMessage { stored_id, order: current.order_seq },
					edited_at,
					previous: StoredRevision {
						body: current.body,
						edited_at: current.edited_at,
						revision_body: current.revision_body,
						revision_edited_at: current.revision_edited_at,
					},
				};
				if outbox::change(origin.as_ref(), conn, &room, &action, &undo)? {
					return Ok((native_message_from_row(conn, &row)?, Vec::new()));
				}
				let actions = pending_actions(origin, &product, &room, action, undo);
				Ok((native_message_from_row(conn, &row)?, actions))
			})
			.await
	}

	/// Place the user's reaction on a message of a host-stored product room.
	pub async fn place_user_reaction(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_id: &str,
		emoji: &str,
	) -> Result<(), ChatStoreError> {
		if emoji.is_empty() {
			return Err(ChatStoreError::InvalidData { reason: "emoji must not be empty".into() });
		}
		let message_id = message_id.to_owned();
		let emoji = emoji.to_owned();
		self
			.write_user_action(product_id, room_id, move |conn, origin, product, room| {
				let stored_id = resolve_message_id(conn, &room.chat_key, &message_id)?;
				let inserted = conn.execute(
					"INSERT OR IGNORE INTO chat_message_reactions (stored_id, participant_id, emoji, seen) VALUES (?1, 'user', ?2, 1)",
					params![stored_id, emoji],
				)?;
				if inserted == 0 {
					return Ok(((), Vec::new()));
				}
				bump_revision(conn)?;
				let action = ChatUserAction::ReactionPlaced {
					message_id: chat_product_message_id(&room.chat_key, &stored_id),
					emoji: emoji.clone(),
				};
				let message = acted_message(conn, stored_id)?;
				let undo = ChatActionUndo::RemoveReaction { message, emoji };
				if outbox::change(origin.as_ref(), conn, &room, &action, &undo)? {
					return Ok(((), Vec::new()));
				}
				Ok(((), pending_actions(origin, &product, &room, action, undo)))
			})
			.await
	}

	/// Remove the user's reaction from a message of a host-stored product room.
	pub async fn remove_user_reaction(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_id: &str,
		emoji: &str,
	) -> Result<(), ChatStoreError> {
		let message_id = message_id.to_owned();
		let emoji = emoji.to_owned();
		self
			.write_user_action(product_id, room_id, move |conn, origin, product, room| {
				let stored_id = resolve_message_id(conn, &room.chat_key, &message_id)?;
				let deleted = conn.execute(
					"DELETE FROM chat_message_reactions WHERE stored_id = ?1 AND participant_id = 'user' AND emoji = ?2",
					params![stored_id, emoji],
				)?;
				if deleted == 0 {
					return Ok(((), Vec::new()));
				}
				bump_revision(conn)?;
				let action = ChatUserAction::ReactionRemoved {
					message_id: chat_product_message_id(&room.chat_key, &stored_id),
					emoji: emoji.clone(),
				};
				let message = acted_message(conn, stored_id)?;
				let undo = ChatActionUndo::RestoreReaction { message, emoji };
				if outbox::change(origin.as_ref(), conn, &room, &action, &undo)? {
					return Ok(((), Vec::new()));
				}
				Ok(((), pending_actions(origin, &product, &room, action, undo)))
			})
			.await
	}

	/// Store a message the user wrote, and decide in the same transaction who
	/// tells the product: the core, as a user action, for a room registered
	/// for user actions, else the host, as a `MessagePosted` action.
	pub async fn append_user_message(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_id: Option<String>,
		body: ChatMessageBody,
		reply_to: Option<String>,
		timestamp: Option<u64>,
	) -> Result<NativeChatSentMessage, ChatStoreError> {
		self.write_user_action(product_id, room_id, move |conn, origin, product, room| {
			let stored_id = match message_id {
				Some(id) if !id.is_empty() => id,
				Some(_) => {
					return Err(ChatStoreError::InvalidData {
						reason: "message id must not be empty".into(),
					});
				},
				None => new_message_id(),
			};
			if chat_product_message_id(&room.chat_key, &stored_id) != stored_id ||
				message_exists(conn, &stored_id)? ||
				message_in_room(
					conn,
					&room.chat_key,
					&chat_stored_message_id(&room.chat_key, &stored_id),
				)? {
				return Err(ChatStoreError::InvalidData {
					reason: format!("message id already stored: {stored_id}"),
				});
			}
			if let Some(reply_to) = &reply_to &&
				!message_in_room(conn, &room.chat_key, reply_to)?
			{
				return Err(ChatStoreError::UnknownMessage);
			}
			let route = if routing_owner(origin.clone(), &room).is_some() {
				NativeChatSendRoute::UserAction
			} else {
				NativeChatSendRoute::MessagePosted
			};
			let status = match route {
				NativeChatSendRoute::UserAction => ChatMessageStatus::Preparing,
				NativeChatSendRoute::MessagePosted => ChatMessageStatus::Sent,
			};
			let timestamp = timestamp.unwrap_or_else(current_unix_millis);
			let order = insert_user_message(
				conn,
				&room,
				&stored_id,
				timestamp,
				&body,
				status,
				reply_to.as_deref(),
			)?;
			bump_revision(conn)?;
			let row = load_message_row(conn, &room.chat_key, &stored_id)?
				.ok_or(ChatStoreError::UnknownMessage)?;
			let mut message = native_message_from_row(conn, &row)?;
			let reply_to = reply_to.map(|id| chat_product_message_id(&room.chat_key, &id));
			if route == NativeChatSendRoute::UserAction &&
				let Some(account) = outbox::account(origin.as_ref())?
			{
				let stored = ActedMessage { stored_id, order };
				let entry = outbox::host_message(&room, &stored, timestamp, body, reply_to);
				outbox::insert_entry(conn, &account, &room.chat_key, &entry, Some(&stored))?;
				message.outbox = entry.status();
				return Ok((NativeChatSentMessage { message, route }, Vec::new()));
			}
			let action = ChatUserAction::NewMessage {
				body,
				reply_to,
				message_id: Some(stored_id.clone()),
				timestamp: Some(timestamp),
			};
			let undo = ChatActionUndo::FailMessage { message: ActedMessage { stored_id, order } };
			let actions = pending_actions(origin, &product, &room, action, undo);
			Ok((NativeChatSentMessage { message, route }, actions))
		})
		.await
	}

	/// Mark messages up to `through_order`, or all messages, seen.
	pub async fn mark_room_seen(
		&self,
		product_id: &ProductId,
		room_id: &str,
		through_order: Option<i64>,
	) -> Result<NativeChatSeenOutcome, ChatStoreError> {
		self
			.write_user_action(product_id, room_id, move |conn, origin, product, room| {
				let seen = unread_from_others(conn, &room.chat_key, through_order)?;
				let messages = conn.execute(
					"UPDATE chat_messages SET unread = 0 WHERE chat_key = ?1 AND unread = 1 AND (?2 IS NULL OR order_seq <= ?2)",
					params![room.chat_key, through_order],
				)?;
				let reactions = conn.execute(
					"UPDATE chat_message_reactions SET seen = 1 WHERE seen = 0 AND stored_id IN (SELECT stored_id FROM chat_messages WHERE chat_key = ?1 AND (?2 IS NULL OR order_seq <= ?2))",
					params![room.chat_key, through_order],
				)?;
				let revision = if messages > 0 || reactions > 0 {
					bump_revision(conn)?
				} else {
					commit_revision_in(conn)?
				};
				let outcome = NativeChatSeenOutcome {
					messages: count_u32(messages),
					reactions: count_u32(reactions),
					commit_revision: revision,
				};
				Ok((outcome, seen_actions(origin, &product, &room, seen)))
			})
			.await
	}

	/// Mark only the indicated messages and reactions seen, by product-visible
	/// id.
	pub async fn mark_messages_seen(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_ids: Vec<String>,
		reaction_message_ids: Vec<String>,
	) -> Result<NativeChatSeenOutcome, ChatStoreError> {
		self.write_user_action(product_id, room_id, move |conn, origin, product, room| {
			let resolve = |ids: Vec<String>| -> Result<Vec<String>, ChatStoreError> {
				let mut stored = Vec::new();
				for id in ids {
					match resolve_message_id(conn, &room.chat_key, &id) {
						Ok(stored_id) => stored.push(stored_id),
						Err(ChatStoreError::UnknownMessage) => continue,
						Err(error) => return Err(error),
					}
				}
				Ok(stored)
			};
			let message_ids = resolve(message_ids)?;
			let reaction_message_ids = resolve(reaction_message_ids)?;
			let mut seen = Vec::new();
			for stored_id in &message_ids {
				if !seen.contains(stored_id) &&
					unread_from_another(conn, &room.chat_key, stored_id)?
				{
					seen.push(stored_id.clone());
				}
			}
			let mark = |ids: &[String], sql: &str| -> Result<u32, ChatStoreError> {
				let mut statement = conn.prepare(sql)?;
				let mut count = 0;
				for id in ids {
					count += statement.execute([id])?;
				}
				Ok(count_u32(count))
			};
			let messages = mark(
				&message_ids,
				"UPDATE chat_messages SET unread = 0 WHERE stored_id = ?1 AND unread = 1",
			)?;
			let reactions = mark(
				&reaction_message_ids,
				"UPDATE chat_message_reactions SET seen = 1 WHERE stored_id = ?1 AND seen = 0",
			)?;
			let commit_revision = if messages > 0 || reactions > 0 {
				bump_revision(conn)?
			} else {
				commit_revision_in(conn)?
			};
			let outcome = NativeChatSeenOutcome { messages, reactions, commit_revision };
			Ok((outcome, seen_actions(origin, &product, &room, seen)))
		})
		.await
	}

	/// Register a room for user actions without preferring a Worker connection.
	pub async fn register_user_actions(
		&self,
		product_id: &ProductId,
		room_id: &str,
		owner: i64,
	) -> Result<UserActionRegistration, ChatStoreError> {
		self.register_worker(product_id, room_id, owner, None, || true, || {}).await
	}
}

fn poll_start<T: Send + 'static>(mut answer: BoxFuture<'static, T>) -> BoxFuture<'static, T> {
	match answer.as_mut().now_or_never() {
		Some(result) => Box::pin(future::ready(result)),
		None => answer,
	}
}

impl UserActionStore for SqliteChatStore {
	async fn declaration_ended(&self, action: &PendingChatUserAction) {
		if let Some(mut worker) = action.origin.as_ref().and_then(|origin| origin.worker.clone()) {
			while worker.changed().await.is_ok() {}
		}
	}

	fn registered_connection(&self, product_id: &ProductId, room_id: &str) -> Option<u64> {
		let routes = self.lock_routes();
		let owner = routes.owner.as_ref()?;
		*owner.rooms.get(product_id)?.get(room_id)?.worker.borrow()
	}

	fn product_declaration(&self, product_id: &ProductId, room_id: &str) -> Arc<CancellationToken> {
		let mut routes = self.lock_routes();
		let key = ProductRoomKey { product_id: product_id.clone(), room_id: room_id.to_owned() };
		if let Some(current) = routes.declarations.get(&key).and_then(Weak::upgrade) {
			return current;
		}
		routes.declarations.retain(|_, declaration| declaration.strong_count() > 0);
		let declaration = Arc::new(CancellationToken::default());
		routes.declarations.insert(key, Arc::downgrade(&declaration));
		declaration
	}

	async fn start_product_request<T: Send + 'static>(
		&self,
		origin: &ProductRequestOrigin,
		generation: u32,
		start: impl FnOnce(Option<u64>) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>> {
		let _order = self.user_action_order.lock().await;
		let routes = self.lock_routes();
		let owner = routes.owner.as_ref().filter(|owner| owner.id == origin.owner)?;
		if origin.session.is_cancelled() || origin.declaration.is_cancelled() {
			return None;
		}
		let preferred = owner.preferred_worker(&origin.product_id, &origin.room_id, generation);
		start(preferred).map(poll_start)
	}

	async fn register_worker(
		&self,
		product_id: &ProductId,
		room_id: &str,
		owner: i64,
		connection: Option<u64>,
		connected: impl Fn() -> bool + Send + 'static,
		registered: impl FnOnce() + Send + 'static,
	) -> Result<UserActionRegistration, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let declaration = self.product_declaration(&product, &room_id);
		let preference_session =
			self.lock_routes().owner.as_ref().and_then(|owner| owner.session.lifetime());
		let store = self.clone();
		let order = self.user_action_order.lock_arc().await;
		if !connected() ||
			declaration.is_cancelled() ||
			preference_session.as_ref().is_some_and(CancellationToken::is_cancelled)
		{
			return Ok(UserActionRegistration::NotOwner);
		}
		Self::complete_write(async move {
			let _order = order;
			let writer = store.clone();
			let registration = store
				.write(move |conn| {
					if !writer.owns_user_actions(owner) {
						return Ok(None);
					}
					let Some(room) = load_room(conn, &product, &room_id)? else { return Ok(None) };
					conn.execute(
						"UPDATE chat_rooms SET user_actions = ?2 WHERE chat_key = ?1",
						params![room.chat_key, owner],
					)?;
					Ok(Some((product, room_id, room)))
				})
				.await?;
			if !store.owns_user_actions(owner) {
				return Ok(UserActionRegistration::NotOwner);
			}
			let Some((product, room_id, room)) = registration else {
				return Ok(UserActionRegistration::UnknownRoom);
			};
			// A disconnect during COMMIT cannot opt in a new room or displace
			// a live Worker. The order lock still excludes later declarations.
			if !connected() ||
				preference_session.as_ref().is_some_and(CancellationToken::is_cancelled)
			{
				if room.user_actions_owner != owner {
					store
						.write(move |conn| {
							conn.execute(
								r#"
									UPDATE chat_rooms SET user_actions = ?2
									WHERE chat_key = ?1 AND user_actions = ?3
								"#,
								params![room.chat_key, room.user_actions_owner, owner],
							)?;
							Ok(())
						})
						.await?;
				}
				return Ok(UserActionRegistration::NotOwner);
			}
			let config_generation = room.config_generation;
			let mut routes = store.lock_routes();
			let Some(current) = routes.owner.as_mut().filter(|current| current.id == owner) else {
				return Ok(UserActionRegistration::NotOwner);
			};
			let rooms = current.rooms.entry(product).or_default();
			if let Some(room) = rooms.get_mut(&room_id) {
				if connection.is_some() {
					room.preference_session = preference_session;
					room.worker.send_replace(connection);
				}
			} else {
				rooms.insert(
					room_id,
					RegisteredRoom {
						config_generation,
						worker: watch::channel(connection).0,
						preference_session,
					},
				);
			}
			drop(routes);
			registered();
			Ok(UserActionRegistration::Registered)
		})
		.await
	}

	async fn start_user_action<T: Send + 'static>(
		&self,
		action: &PendingChatUserAction,
		start: impl Fn(u64) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>> {
		let origin = action.origin.as_ref()?;
		let mut worker = origin.worker.clone()?;
		loop {
			{
				let _order = self.user_action_order.lock().await;
				let routes = self.lock_routes();
				let owner = routes.owner.as_ref().filter(|owner| owner.id == origin.owner)?;
				let room = owner.rooms.get(&action.product_id)?.get(&action.request.room_id)?;
				if room.config_generation != action.config_generation ||
					worker.has_changed().is_err() ||
					action.session()?.is_cancelled()
				{
					return None;
				}
				let connection = *worker.borrow_and_update();
				if let Some(answer) = connection.and_then(&start) {
					return Some(poll_start(answer));
				}
			}
			worker.changed().await.ok()?;
		}
	}
}

impl SqliteChatStore {
	/// A successful declaration or deletion ends the old registration before
	/// another write, registration or dispatch can use the room.
	async fn write_room_declaration<T: Send + 'static>(
		&self,
		product: ProductId,
		room_id: String,
		event: ProductRoomEvent,
		write: impl FnOnce(&Connection) -> Result<T, ChatStoreError> + Send + 'static,
	) -> Result<T, ChatStoreError> {
		let order = self.user_action_order.lock_arc().await;
		let store = self.clone();
		Self::complete_write(async move {
			let _order = order;
			let value = store.write(write).await?;
			let key = ProductRoomKey { product_id: product, room_id };
			let (hub, declaration) = {
				let mut routes = store.lock_routes();
				if let Some(owner) = routes.owner.as_mut() &&
					let Some(rooms) = owner.rooms.get_mut(&key.product_id)
				{
					rooms.remove(&key.room_id);
					if rooms.is_empty() {
						owner.rooms.remove(&key.product_id);
					}
				}
				let declaration =
					routes.declarations.remove(&key).and_then(|entry| entry.upgrade());
				(routes.product_rooms.hub(), declaration)
			};
			if let Some(declaration) = declaration {
				declaration.cancel();
			}
			event.end_declaration(&hub, &key);
			Ok(value)
		})
		.await
	}

	/// Write what the product's answer to a user action means: a taken new
	/// message is `Sent`, and a refused action is undone. A new message whose
	/// outcome is unknown is `Failed`, which a later receipt of delivery still
	/// moves on; an edit or a reaction whose outcome is unknown stays. A
	/// verdict on a message the store deleted and kept again under the same id
	/// changes nothing. A refused action whose undo a later action inherited
	/// is not settled here: that action undoes both.
	pub async fn settle_user_action(
		&self,
		action: PendingChatUserAction,
		verdict: ChatUserActionVerdict,
	) -> Result<(), ChatStoreError> {
		let mut order = self.user_action_order.lock().await;
		self.write_verdict(&mut order, action, verdict).await
	}

	async fn write_verdict(
		&self,
		pending: &mut PendingUndos,
		action: PendingChatUserAction,
		verdict: ChatUserActionVerdict,
	) -> Result<(), ChatStoreError> {
		let undo = pending.settle(action.undo, &verdict);
		let reveal = undo.target().is_some() &&
			action.origin.as_ref().is_some_and(|origin| !origin.is_current(self));
		if matches!(undo, ChatActionUndo::Nothing) {
			return Ok(());
		}
		let product_id = action.product_id.clone();
		let room_id = action.request.room_id.clone();
		let refusal = match &verdict {
			ChatUserActionVerdict::Refused { product_reason, .. } => {
				refusal_of(&action.request.action, product_reason.clone())
			},
			ChatUserActionVerdict::Accepted | ChatUserActionVerdict::Unknown { .. } => None,
		};
		let undone = self
			.write(move |conn| {
				let changed = match (verdict, undo) {
					(ChatUserActionVerdict::Accepted, ChatActionUndo::FailMessage { message }) => {
						advance_acted_status(conn, &message, ChatMessageStatus::Sent)?
					},
					(
						ChatUserActionVerdict::Unknown { .. },
						ChatActionUndo::FailMessage { message },
					) => advance_acted_status(conn, &message, ChatMessageStatus::Failed)?,
					(ChatUserActionVerdict::Accepted | ChatUserActionVerdict::Unknown { .. }, _) => {
						false
					},
					(ChatUserActionVerdict::Refused { .. }, undo) => {
						return undo_user_action(conn, undo).and_then(|undone| {
							if undone {
								bump_revision(conn)?;
							}
							Ok(undone)
						});
					},
				};
				if changed || reveal {
					bump_revision(conn)?;
				}
				Ok(false)
			})
			.await?;
		// Only a refusal that still changed what the user sees is news: a later
		// change, or a message the room keeps again under the same id, makes it
		// stale.
		if let Some(refusal) = refusal.filter(|_| undone) &&
			action.origin.as_ref().is_some_and(|origin| origin.is_current(self))
		{
			self.publish_refusal(&product_id, &room_id, refusal);
		}
		Ok(())
	}

	/// Mark `Failed` every message of the user still `Preparing` that the
	/// outbox does not hold. Only the process that opened the store, before it
	/// sends anything, calls this: such a message was on its way when an
	/// earlier process stopped. A message the outbox holds goes again. Answers
	/// how many it marked.
	pub async fn fail_interrupted_sends(&self) -> Result<usize, ChatStoreError> {
		self.write(|conn| {
			let failed = conn.execute(
				r#"
					UPDATE chat_messages
					SET status = ?1
					WHERE author = ?2 AND status = ?3 AND NOT EXISTS (
						SELECT 1
						FROM chat_outbox o
						WHERE o.stored_id = chat_messages.stored_id
							AND o.stored_order = chat_messages.order_seq
					)
				"#,
				params![
					status_code(ChatMessageStatus::Failed),
					author_code(ChatMessageAuthor::User),
					status_code(ChatMessageStatus::Preparing),
				],
			)?;
			if failed > 0 {
				bump_revision(conn)?;
			}
			Ok(failed)
		})
		.await
	}

	/// Find messages of `product_id` whose searchable text contains `query`.
	pub async fn search_messages(
		&self,
		product_id: &ProductId,
		query: &str,
		limit: u32,
	) -> Result<Vec<NativeChatMessage>, ChatStoreError> {
		let product = product_id.clone();
		let pattern = format!("%{}%", escape_like(query));
		let origin = self.capture_origin(None);
		let account = self.signed_in_account();
		let pending = self.user_action_order.lock().await;
		let visible = pending.visibility(self);
		let messages = self
			.read(move |conn| {
				let limit = i64::from(limit.min(200));
				let mut stmt = conn.prepare(&format!(
					r#"
						SELECT {MESSAGE_COLUMNS}
						FROM chat_messages
						WHERE {visible}
							AND chat_key IN (SELECT chat_key FROM chat_rooms WHERE product_id = ?2)
							AND searchable_content LIKE ?3 ESCAPE '\'
						ORDER BY order_seq DESC
						LIMIT ?4
					"#
				))?;
				let rows = stmt
					.query_map(
						params![
							account.as_ref().map(|key| key.as_slice()),
							product.as_str(),
							pattern,
							limit
						],
						message_row_from,
					)?
					.collect::<Result<Vec<_>, _>>()?;
				rows.iter().map(|row| native_message_from_row(conn, row)).collect()
			})
			.await?;
		Ok(if self.can_show(origin.as_ref(), account) { messages } else { Vec::new() })
	}

	/// All product rooms of `product_id` as the product list sees them.
	async fn platform_rooms(
		&self,
		product_id: &ProductId,
	) -> Result<Vec<ChatRoom>, ChatStoreError> {
		let product = product_id.clone();
		self.read(move |conn| {
			let mut stmt = conn.prepare(
				r#"SELECT room_id
				   FROM chat_rooms
				   WHERE product_id = ?1
				   ORDER BY room_id"#,
			)?;
			let rooms = stmt
				.query_map(params![product.as_str()], |row| {
					Ok(ChatRoom {
						room_id: row.get(0)?,
						participating_as: truapi::latest::ChatRoomParticipation::RoomHost,
					})
				})?
				.collect::<Result<Vec<_>, _>>()?;
			Ok(rooms)
		})
		.await
	}

	async fn room_list_item(
		&self,
		product_id: &ProductId,
	) -> Result<HostChatListSubscribeItem, GenericError> {
		let rooms = self.platform_rooms(product_id).await.map_err(store_error)?;
		Ok(HostChatListSubscribeItem { rooms })
	}

	async fn publish_room_list(&self, product_id: ProductId) {
		let Ok(item) = self.room_list_item(&product_id).await else {
			return;
		};
		let mut subscriptions =
			self.subscriptions.lock().expect("chat room subscriptions mutex poisoned");
		subscriptions.retain(|subscription| {
			!subscription.sender.is_closed() &&
				(subscription.product_id != product_id ||
					subscription.sender.unbounded_send(Ok(item.clone())).is_ok())
		});
	}

	/// Delete a product room and its history. Answers whether it existed.
	pub async fn delete_room(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<bool, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let event = ProductRoomEvent::Deleted;
		let deleted = self
			.write_room_declaration(product.clone(), room_id.clone(), event, move |conn| {
				let deleted = conn.execute(
					r#"DELETE FROM chat_rooms
					   WHERE product_id = ?1 AND room_id = ?2"#,
					params![product.as_str(), room_id],
				)?;
				if deleted > 0 {
					bump_revision(conn)?;
				}
				Ok(deleted > 0)
			})
			.await?;
		if deleted {
			self.publish_room_list(product_id.clone()).await;
		}
		Ok(deleted)
	}

	/// Decide and apply one feed update in one write transaction.
	pub async fn update_feed_atomic(
		&self,
		product: &ProductContext,
		request: HostChatUpdateFeedRequest,
	) -> Result<ChatFeedOutcome, GenericError> {
		let product_id = product.product_id.clone();
		let HostChatUpdateFeedRequest { room_id, update } = request;
		let sender = OutboxSender::capture(self);
		let rooms = self.product_rooms();
		let declaration = self.product_declaration(&product_id, &room_id);
		let order = self.user_action_order.lock_arc().await;
		if declaration.is_cancelled() || rooms.ended() {
			return Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownRoom });
		}
		let key = ProductRoomKey { product_id: product_id.clone(), room_id: room_id.clone() };
		let store = self.clone();
		Self::complete_write(async move {
			let _order = order;
			let write = move |conn: &Connection| {
				let prepared = prepare_chat_feed_update(update);
				let snapshot = read_feed_snapshot(conn, &product_id, &room_id, prepared.read())?;
				// The product keeps the messages of this room: the update goes
				// to its open screens, never to the database.
				let mut product_kept = snapshot
					.as_ref()
					.is_some_and(|room| !room.persist)
					.then(|| prepared.update().clone());
				let outcome = match chat_feed_decision(&prepared, snapshot.as_ref()) {
					Err(_) => {
						return Err(ChatStoreError::InvalidData {
							reason: format!(
								"the store read messages that room {room_id} was not asked for"
							),
						});
					},
					Ok(ChatFeedDecision::Refuse { error }) => ChatFeedOutcome::Refused { error },
					Ok(ChatFeedDecision::Apply { write: ChatFeedWrite::Nothing }) => {
						ChatFeedOutcome::Applied
					},
					Ok(ChatFeedDecision::Apply { write }) => {
						let room = load_room(conn, &product_id, &room_id)?
							.ok_or(ChatStoreError::UnknownRoom)?;
						apply_feed_write(conn, &room, write, prepared.update())?;
						bump_revision(conn)?;
						ChatFeedOutcome::Applied
					},
				};
				if matches!(outcome, ChatFeedOutcome::Applied) &&
					matches!(prepared.update(), ChatFeedUpdate::StatusChanged { .. }) &&
					let Some(room) = load_room(conn, &product_id, &room_id)? &&
					let Some(created) = outbox::receipt(conn, &room, &sender, prepared.update())?
				{
					product_kept = Some(created);
				}
				Ok((outcome, product_kept))
			};
			let (outcome, product_kept) = store.write(write).await?;
			if let (ChatFeedOutcome::Applied, Some(update)) = (&outcome, product_kept) {
				rooms.publish_feed(&key, update);
			}
			Ok(outcome)
		})
		.await
		.map_err(store_error)
	}
}

#[async_trait::async_trait]
impl ChatPlatform for SqliteChatStore {
	async fn create_chat_room(
		&self,
		product: &ProductContext,
		room_id: String,
		request: HostChatCreateRoomRequest,
	) -> Result<ChatRoomRegistrationStatus, HostChatCreateRoomError> {
		let product_id = product.product_id.clone();
		let HostChatCreateRoomRequest { name, icon, config, .. } = request;
		let support = self.room_support;
		let event = ProductRoomEvent::Reset;
		let result = self
			.write_room_declaration(product_id.clone(), room_id.clone(), event, move |conn| {
				if legacy_room_blocked(conn, &product_id, &room_id)? {
					return Err(ChatStoreError::InvalidData {
						reason: format!(
							"room {room_id} stays in legacy native storage and cannot be created in the chat store"
						),
					});
				}
				let now = to_i64(current_unix_millis());
				let icon_bytes = icon.as_ref().map(Encode::encode);
				let existing = load_room(conn, &product_id, &room_id)?;
				let stored_config = existing.as_ref().and_then(|room| room.config.clone());
				let decision = chat_room_config_decision(stored_config, config, support);
				let status = if let Some(existing) = existing {
					let (config_bytes, config_generation, discard_history) = match decision {
						ChatRoomConfigDecision::Unsupported => {
							return Err(ChatStoreError::UnsupportedConfig);
						},
						ChatRoomConfigDecision::Unchanged => (
							existing.config.clone(),
							existing.config_generation,
							false,
						),
						ChatRoomConfigDecision::Store { config, discard_history } => (
							Some(config),
							existing.config_generation + 1,
							discard_history,
						),
					};
					// Each declaration ends the room's registration for user
					// actions: a product registers again after it.
					let changed = existing.name != name ||
						existing.icon != icon_bytes ||
						existing.config != config_bytes ||
						existing.config_generation != config_generation ||
						existing.user_actions_owner != 0 ||
						discard_history;
					if changed {
						if discard_history {
							conn.execute(
								r#"DELETE FROM chat_messages
								   WHERE chat_key = ?1"#,
								params![existing.chat_key],
							)?;
						}
						let preview = if discard_history { None } else { existing.preview };
						let (badge_kind, badge_count) = if discard_history {
							(0, 0)
						} else {
							(existing.badge_kind, existing.badge_count)
						};
						conn.execute(
							"UPDATE chat_rooms SET name = ?1, icon = ?2, config = ?3, config_generation = ?4, preview = ?5, badge_kind = ?6, badge_count = ?7, updated_at = ?8, user_actions = 0 WHERE product_id = ?9 AND room_id = ?10",
							params![
								name,
								icon_bytes,
								config_bytes,
								to_i64(u64::from(config_generation)),
								preview,
								badge_kind,
								badge_count,
								now,
								product_id.as_str(),
								room_id,
							],
						)?;
						if config_generation != existing.config_generation {
							let room = load_room(conn, &product_id, &room_id)?
								.ok_or(ChatStoreError::UnknownRoom)?;
							outbox::retire_generation(conn, &room)?;
						}
						bump_revision(conn)?;
					}
					ChatRoomRegistrationStatus::Exists
				} else {
					let (config_bytes, config_generation): (Option<Vec<u8>>, u32) = match decision {
						ChatRoomConfigDecision::Unsupported => {
							return Err(ChatStoreError::UnsupportedConfig);
						},
						ChatRoomConfigDecision::Unchanged => (None, 0),
						ChatRoomConfigDecision::Store { config, .. } => (Some(config), 1),
					};
					let chat_key = product_chat_key(&product_id, &room_id);
					conn.execute(
						r#"INSERT INTO chat_rooms (
						       product_id, room_id, chat_key, name, icon, description, placeholder,
						       footer, config, config_generation, preview, badge_kind, badge_count,
						       created_at, updated_at
						   )
						   VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, NULL, ?6, ?7, NULL, 0, 0, ?8, ?8)"#,
						params![
							product_id.as_str(),
							room_id,
							chat_key,
							name,
							icon_bytes,
							config_bytes,
							to_i64(u64::from(config_generation)),
							now,
						],
					)?;
					bump_revision(conn)?;
					ChatRoomRegistrationStatus::New
				};
				Ok(status)
			})
			.await;
		match result {
			Ok(status) => {
				if status == ChatRoomRegistrationStatus::New {
					self.publish_room_list(product.product_id.clone()).await;
				}
				Ok(status)
			},
			Err(ChatStoreError::UnsupportedConfig) => {
				Err(HostChatCreateRoomError::UnsupportedConfig)
			},
			Err(error) => Err(HostChatCreateRoomError::Unknown { reason: error.to_string() }),
		}
	}

	async fn register_chat_bot(
		&self,
		product: &ProductContext,
		request: HostChatRegisterBotRequest,
	) -> Result<HostChatRegisterBotResponse, HostChatRegisterBotError> {
		let product_id = product.product_id.clone();
		let result = self
			.write(move |conn| {
				let now = to_i64(current_unix_millis());
				let inserted = conn.execute(
					r#"INSERT INTO chat_bots (product_id, bot_id, name, icon, created_at)
					   VALUES (?1, ?2, ?3, ?4, ?5)
					   ON CONFLICT(product_id, bot_id) DO NOTHING"#,
					params![product_id.as_str(), request.bot_id, request.name, request.icon, now],
				)?;
				if inserted > 0 {
					bump_revision(conn)?;
					Ok(ChatBotRegistrationStatus::New)
				} else {
					Ok(ChatBotRegistrationStatus::Exists)
				}
			})
			.await;
		result
			.map(|status| HostChatRegisterBotResponse { status })
			.map_err(|error| HostChatRegisterBotError::Unknown { reason: error.to_string() })
	}

	async fn post_chat_message(
		&self,
		product: &ProductContext,
		request: HostChatPostMessageRequest,
	) -> Result<HostChatPostMessageResponse, HostChatPostMessageError> {
		let body = post_message_body(request.payload, request.alt)
			.map_err(|error| HostChatPostMessageError::Unknown { reason: error.to_string() })?;
		let product_id = product.product_id.clone();
		let room_id = request.room_id;
		let result = self
			.write(move |conn| {
				let room = host_stored_room(conn, &product_id, &room_id)?;
				let stored_id = new_message_id();
				let (body_bytes, body_kind, searchable) = encode_body_parts(&body);
				let order = next_order(conn)?;
				let now = to_i64(current_unix_millis());
				conn.execute(
					r#"INSERT INTO chat_messages (
					       stored_id, chat_key, room_id, author, origin_participant_id, timestamp,
					       body, body_kind, searchable_content, status, reply_to, edited_at,
					       request, unread, order_seq, revision_body, revision_edited_at
					   )
					   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, NULL, 0, 1, ?11, NULL, NULL)"#,
					params![
						stored_id,
						room.chat_key,
						room.room_id,
						author_code(ChatMessageAuthor::Product),
						"product",
						now,
						body_bytes,
						body_kind,
						searchable,
						status_code(ChatMessageStatus::Sent),
						order,
					],
				)?;
				bump_revision(conn)?;
				Ok(stored_id)
			})
			.await;
		result
			.map(|message_id| HostChatPostMessageResponse { message_id })
			.map_err(|error| HostChatPostMessageError::Unknown { reason: error.to_string() })
	}

	async fn set_chat_room_footer(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomFooterRequest,
	) -> Result<(), GenericError> {
		let product_id = product.product_id.clone();
		let footer = match request.footer {
			ChatRoomFooter::TextInput => None,
			footer => Some(footer.encode()),
		};
		self.write(move |conn| {
			let room = load_room(conn, &product_id, &request.room_id)?
				.ok_or(ChatStoreError::UnknownRoom)?;
			if room.footer != footer {
				conn.execute(
					r#"UPDATE chat_rooms
					   SET footer = ?1, updated_at = ?2
					   WHERE product_id = ?3 AND room_id = ?4"#,
					params![
						footer,
						to_i64(current_unix_millis()),
						product_id.as_str(),
						request.room_id,
					],
				)?;
				bump_revision(conn)?;
			}
			Ok(())
		})
		.await
		.map_err(store_error)
	}

	fn subscribe_chat_rooms(
		&self,
		product: &ProductContext,
	) -> BoxStream<'static, Result<HostChatListSubscribeItem, GenericError>> {
		let (sender, receiver) = mpsc::unbounded();
		self.subscriptions
			.lock()
			.expect("chat room subscriptions mutex poisoned")
			.push(RoomSubscription { product_id: product.product_id.clone(), sender });
		let store = self.clone();
		let product_id = product.product_id.clone();
		stream::once(async move { store.room_list_item(&product_id).await })
			.chain(receiver)
			.boxed()
	}

	async fn chat_room(
		&self,
		product: &ProductContext,
		room_id: String,
	) -> Result<ChatRoomState, GenericError> {
		let product_id = product.product_id.clone();
		self.read(move |conn| {
			Ok(load_room(conn, &product_id, &room_id)?
				.map(|room| ChatRoomState::Hosted { config: room_config(&room) }))
		})
		.await
		.map(|room| room.unwrap_or(ChatRoomState::Unknown))
		.map_err(store_error)
	}

	async fn set_chat_room_metadata(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomMetadataRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		let product_id = product.product_id.clone();
		self.write(move |conn| {
			let room = load_room(conn, &product_id, &request.room_id)?
				.ok_or(ChatStoreError::UnknownRoom)?;
			let icon = match &request.metadata.icon {
				ChatIconChange::Keep => room.icon.clone(),
				ChatIconChange::Remove => None,
				ChatIconChange::Set(icon) => Some(icon.encode()),
			};
			let changed = room.name != request.metadata.name ||
				room.description != request.metadata.description ||
				room.placeholder != request.metadata.placeholder ||
				room.icon != icon;
			if changed {
				conn.execute(
					r#"UPDATE chat_rooms
					   SET name = ?1, description = ?2, placeholder = ?3, icon = ?4, updated_at = ?5
					   WHERE product_id = ?6 AND room_id = ?7"#,
					params![
						request.metadata.name,
						request.metadata.description,
						request.metadata.placeholder,
						icon,
						to_i64(current_unix_millis()),
						product_id.as_str(),
						request.room_id,
					],
				)?;
				bump_revision(conn)?;
			}
			Ok(ChatRoomChangeOutcome::Applied)
		})
		.await
		.map_err(store_error)
	}

	async fn set_chat_room_preview(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomPreviewRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		let product_id = product.product_id.clone();
		self.write(move |conn| {
			let room = load_room(conn, &product_id, &request.room_id)?
				.ok_or(ChatStoreError::UnknownRoom)?;
			if !room_config(&room).product_source && request.preview.shows_the_user() {
				return Err(ChatStoreError::HostStoredRoom);
			}
			let (badge_kind, badge_count) = badge_columns(&request.preview);
			let preview = encode_chat_room_preview(request.preview);
			if room.preview.as_deref() != Some(preview.as_slice()) ||
				room.badge_kind != badge_kind ||
				room.badge_count != badge_count
			{
				conn.execute(
					r#"UPDATE chat_rooms
					   SET preview = ?1, badge_kind = ?2, badge_count = ?3, updated_at = ?4
					   WHERE product_id = ?5 AND room_id = ?6"#,
					params![
						preview,
						badge_kind,
						badge_count,
						to_i64(current_unix_millis()),
						product_id.as_str(),
						request.room_id,
					],
				)?;
				bump_revision(conn)?;
			}
			Ok(ChatRoomChangeOutcome::Applied)
		})
		.await
		.map_err(store_error)
	}

	async fn delete_chat_room(
		&self,
		product: &ProductContext,
		request: HostChatDeleteRoomRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		self.delete_room(&product.product_id, &request.room_id)
			.await
			.map_err(store_error)?;
		Ok(ChatRoomChangeOutcome::Applied)
	}

	async fn update_chat_feed(
		&self,
		product: &ProductContext,
		request: HostChatUpdateFeedRequest,
		_persist: bool,
	) -> Result<ChatFeedOutcome, GenericError> {
		self.update_feed_atomic(product, request).await
	}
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

const ROOM_COLUMNS: &str = "product_id, room_id, chat_key, name, icon, description, placeholder, footer, config, config_generation, preview, badge_kind, badge_count, created_at, updated_at, user_actions";
const MESSAGE_COLUMNS: &str = "stored_id, chat_key, room_id, author, origin_participant_id, timestamp, body, body_kind, searchable_content, status, reply_to, edited_at, request, unread, order_seq, revision_body, revision_edited_at, reply_to_pending";

// Even a delivered message can still show an optimistic edit or reaction.
// Its outbox row, not its receipt, decides whether it is private to ?1.
const VISIBLE_TO_ACCOUNT: &str = r#"NOT EXISTS (
	SELECT 1 FROM chat_outbox AS pending
	WHERE pending.stored_id = chat_messages.stored_id
		AND pending.stored_order = chat_messages.order_seq
		AND pending.account IS NOT ?1
)"#;

fn room_from_row(row: &Row<'_>) -> rusqlite::Result<RoomRow> {
	Ok(RoomRow {
		room_id: row.get(1)?,
		chat_key: row.get(2)?,
		name: row.get(3)?,
		icon: row.get(4)?,
		description: row.get(5)?,
		placeholder: row.get(6)?,
		footer: row.get(7)?,
		config: row.get(8)?,
		config_generation: to_u32(row.get::<_, i64>(9)?),
		preview: row.get(10)?,
		badge_kind: row.get(11)?,
		badge_count: row.get(12)?,
		created_at: to_u64(row.get::<_, i64>(13)?),
		updated_at: to_u64(row.get::<_, i64>(14)?),
		user_actions_owner: row.get(15)?,
	})
}

fn message_row_from(row: &Row<'_>) -> rusqlite::Result<MessageRow> {
	Ok(MessageRow {
		stored_id: row.get(0)?,
		chat_key: row.get(1)?,
		room_id: row.get(2)?,
		author: row.get(3)?,
		origin_participant_id: row.get(4)?,
		timestamp: to_u64(row.get::<_, i64>(5)?),
		body: row.get(6)?,
		status: row.get(9)?,
		reply_to: row.get(10)?,
		edited_at: row.get::<_, Option<i64>>(11)?.map(to_u64),
		request: row.get::<_, i64>(12)? != 0,
		unread: row.get::<_, i64>(13)? != 0,
		order_seq: row.get(14)?,
		revision_body: row.get(15)?,
		revision_edited_at: row.get::<_, Option<i64>>(16)?.map(to_u64),
		reply_to_pending: row.get(17)?,
	})
}

/// The room `room_id` of `product_id`, when the host stores its messages. The
/// user's messages, edits, reactions and seen marks of a room whose product
/// keeps its messages never reach the database: they go to the product
/// through its open screen.
fn host_stored_room(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
) -> Result<RoomRow, ChatStoreError> {
	let room = load_room(conn, product_id, room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
	if room_config(&room).product_source {
		return Err(ChatStoreError::ProductStoredRoom);
	}
	Ok(room)
}

fn load_room(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
) -> Result<Option<RoomRow>, ChatStoreError> {
	if legacy_room_blocked(conn, product_id, room_id)? {
		return Ok(None);
	}
	const SQL: &str = const_format::concatcp!(
		r#"SELECT "#,
		ROOM_COLUMNS,
		r#"
		FROM chat_rooms
		WHERE product_id = ?1 AND room_id = ?2"#,
	);
	Ok(conn
		.query_row(SQL, params![product_id.as_str(), room_id], room_from_row)
		.optional()?)
}

fn legacy_room_blocked(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
) -> Result<bool, ChatStoreError> {
	Ok(legacy_room_block_retryable(conn, product_id, room_id)?.is_some())
}

fn legacy_room_block_retryable(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
) -> Result<Option<bool>, ChatStoreError> {
	let retryable: Option<i64> = conn
		.query_row(
			r#"SELECT retryable
			   FROM chat_legacy_room_blocks
			   WHERE product_id = ?1 AND room_id = ?2"#,
			params![product_id.as_str(), room_id],
			|row| row.get(0),
		)
		.optional()?;
	Ok(retryable.map(|value| value != 0))
}

const ROOM_IMPORTED: &str = r#"
	SELECT EXISTS(
		SELECT 1
		FROM chat_imported_rooms
		WHERE product_id = ?1 AND room_id = ?2
	)
"#;

fn legacy_room_imported_or_active(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
) -> Result<bool, ChatStoreError> {
	const SQL: &str = const_format::concatcp!(
		ROOM_IMPORTED,
		r#"OR EXISTS(
			SELECT 1
			FROM chat_rooms
			WHERE product_id = ?1 AND room_id = ?2
		)"#,
	);
	let imported_or_active: i64 =
		conn.query_row(SQL, params![product_id.as_str(), room_id], |row| row.get(0))?;
	Ok(imported_or_active != 0)
}

fn resolve_message_id(
	conn: &Connection,
	chat_key: &str,
	message_id: &str,
) -> Result<String, ChatStoreError> {
	let pushed_id = chat_stored_message_id(chat_key, message_id);
	if message_in_room(conn, chat_key, &pushed_id)? {
		return Ok(pushed_id);
	}
	if chat_product_message_id(chat_key, message_id) == message_id &&
		message_in_room(conn, chat_key, message_id)?
	{
		return Ok(message_id.to_owned());
	}
	Err(ChatStoreError::UnknownMessage)
}

fn load_message_row(
	conn: &Connection,
	chat_key: &str,
	stored_id: &str,
) -> Result<Option<MessageRow>, ChatStoreError> {
	const SQL: &str = const_format::concatcp!(
		r#"SELECT "#,
		MESSAGE_COLUMNS,
		r#"
		FROM chat_messages
		WHERE chat_key = ?1 AND stored_id = ?2"#,
	);
	Ok(conn.query_row(SQL, params![chat_key, stored_id], message_row_from).optional()?)
}

fn room_config(room: &RoomRow) -> ChatRoomConfig {
	room.config.clone().and_then(decode_chat_room_config).unwrap_or_default()
}

fn room_footer(room: &RoomRow) -> ChatRoomFooter {
	room.footer
		.as_ref()
		.and_then(|bytes| ChatRoomFooter::decode_all(&mut bytes.as_slice()).ok())
		.unwrap_or(ChatRoomFooter::TextInput)
}

fn room_icon(room: &RoomRow) -> Option<ImageSource> {
	room.icon
		.as_ref()
		.and_then(|bytes| ImageSource::decode_all(&mut bytes.as_slice()).ok())
}

fn room_badge_kind(kind: i64) -> Result<NativeChatBadgeKind, ChatStoreError> {
	match kind {
		0 => Ok(NativeChatBadgeKind::HostDefault),
		1 => Ok(NativeChatBadgeKind::UnreadCount),
		2 => Ok(NativeChatBadgeKind::Image),
		other => {
			Err(ChatStoreError::InvalidData { reason: format!("unknown chat badge kind {other}") })
		},
	}
}

fn room_summary(
	conn: &Connection,
	product_id: &ProductId,
	room: &RoomRow,
	account: Option<&[u8; 32]>,
	visible: &str,
) -> Result<NativeChatRoom, ChatStoreError> {
	let config = room_config(room);
	let badge_kind = room_badge_kind(room.badge_kind)?;
	let unseen_count: i64 = conn.query_row(
		r#"SELECT COUNT(*)
		   FROM chat_messages
		   WHERE chat_key = ?1 AND unread = 1 AND author != ?2 AND body_kind != 2"#,
		params![room.chat_key, author_code(ChatMessageAuthor::User)],
		|row| row.get(0),
	)?;
	let unseen_reaction: bool = conn.query_row(
		r#"SELECT EXISTS(
		       SELECT 1
		       FROM chat_message_reactions r
		       JOIN chat_messages m ON m.stored_id = r.stored_id
		       WHERE m.chat_key = ?1 AND r.seen = 0
		   )"#,
		params![room.chat_key],
		|row| row.get::<_, i64>(0).map(|value| value != 0),
	)?;
	let sql = format!(
		r#"
			SELECT {MESSAGE_COLUMNS}
			FROM chat_messages
			WHERE {visible} AND chat_key = ?2 AND body_kind != 2
			ORDER BY order_seq DESC
			LIMIT 1
		"#
	);
	let last = conn
		.query_row(
			&sql,
			params![account.map(|key| key.as_slice()), room.chat_key],
			message_row_from,
		)
		.optional()?;
	let (last_message, last_message_order, last_message_timestamp, last_revision) = match &last {
		Some(message) => {
			let body = decode_body(&message.body)?;
			let preview = ChatPreviewMessage {
				message_id: chat_product_message_id(&room.chat_key, &message.stored_id),
				origin: ChatMessageOrigin { participant_id: message.origin_participant_id.clone() },
				timestamp: message.timestamp,
				body,
				status: status_from_code(message.status)?,
				reply_to: message
					.reply_to
					.as_deref()
					.map(|id| chat_product_message_id(&room.chat_key, id))
					.or_else(|| message.reply_to_pending.clone()),
				edited_at: message.edited_at,
				request: message.request,
			};
			let revision = message
				.revision_body
				.as_ref()
				.map(|bytes| -> Result<NativeChatRevision, ChatStoreError> {
					Ok(NativeChatRevision {
						body: decode_body(bytes)?,
						edited_at: message.revision_edited_at,
					})
				})
				.transpose()?;
			(Some(preview), Some(message.order_seq), Some(message.timestamp), revision)
		},
		None => (None, None, None, None),
	};
	Ok(NativeChatRoom {
		product_id: product_id.clone(),
		room_id: room.room_id.clone(),
		name: room.name.clone(),
		description: room.description.clone(),
		icon: room_icon(room),
		placeholder: room.placeholder.clone(),
		footer: room_footer(room),
		config,
		stored_config: room.config.clone(),
		config_generation: room.config_generation,
		stored_preview: room.preview.clone(),
		badge_kind,
		badge_count: to_u32(room.badge_count),
		unseen_count: to_u32(unseen_count),
		unseen_reaction,
		last_message,
		last_message_stored_id: last.as_ref().map(|message| message.stored_id.clone()),
		last_message_order,
		last_message_timestamp,
		last_revision,
		created_at: room.created_at,
		updated_at: room.updated_at,
	})
}

fn native_message_from_row(
	conn: &Connection,
	row: &MessageRow,
) -> Result<NativeChatMessage, ChatStoreError> {
	let body = decode_body(&row.body)?;
	let reactions = load_reactions(conn, &row.stored_id)?;
	let revision = row
		.revision_body
		.as_ref()
		.map(|bytes| -> Result<NativeChatRevision, ChatStoreError> {
			Ok(NativeChatRevision { body: decode_body(bytes)?, edited_at: row.revision_edited_at })
		})
		.transpose()?;
	Ok(NativeChatMessage {
		stored_id: row.stored_id.clone(),
		message_id: chat_product_message_id(&row.chat_key, &row.stored_id),
		room_id: row.room_id.clone(),
		author: author_from_code(row.author)?,
		origin: ChatMessageOrigin { participant_id: row.origin_participant_id.clone() },
		timestamp: row.timestamp,
		body,
		status: status_from_code(row.status)?,
		reply_to: row.reply_to.clone(),
		reply_to_message_id: row
			.reply_to
			.as_deref()
			.map(|id| chat_product_message_id(&row.chat_key, id))
			.or_else(|| row.reply_to_pending.clone()),
		edited_at: row.edited_at,
		request: row.request,
		order: row.order_seq,
		unread: row.unread,
		reactions,
		revision,
		outbox: None,
	})
}

fn load_reactions(
	conn: &Connection,
	stored_id: &str,
) -> Result<Vec<ChatReactionSummary>, ChatStoreError> {
	let mut stmt = conn.prepare(
		r#"SELECT emoji, participant_id, seen
		   FROM chat_message_reactions
		   WHERE stored_id = ?1
		   ORDER BY emoji ASC, participant_id ASC"#,
	)?;
	let mut reactions: BTreeMap<String, (u32, bool, bool)> = BTreeMap::new();
	let rows = stmt.query_map(params![stored_id], |row| {
		Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)? != 0))
	})?;
	for row in rows {
		let (emoji, participant_id, seen) = row?;
		let entry = reactions.entry(emoji).or_insert((0, false, false));
		entry.0 = entry.0.saturating_add(1);
		if participant_id == "user" {
			entry.1 = true;
		}
		if !seen {
			entry.2 = true;
		}
	}
	Ok(reactions
		.into_iter()
		.map(|(emoji, (count, reacted_by_user, unseen))| ChatReactionSummary {
			emoji,
			count,
			reacted_by_user,
			unseen,
		})
		.collect())
}

fn read_feed_snapshot(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
	read: &ChatFeedRead,
) -> Result<Option<ChatFeedRoomSnapshot>, ChatStoreError> {
	let Some(room) = load_room(conn, product_id, room_id)? else {
		return Ok(None);
	};
	let chat_key = room.chat_key.as_str();
	let matches = |id: &str| -> Result<ChatFeedMatches, ChatStoreError> {
		Ok(ChatFeedMatches {
			pushed: stored_message_at(conn, chat_key, &chat_stored_message_id(chat_key, id))?,
			bare: if chat_product_message_id(chat_key, id) == id {
				stored_message_at(conn, chat_key, id)?
			} else {
				None
			},
		})
	};
	let persist = !room_config(&room).product_source;
	Ok(Some(ChatFeedRoomSnapshot {
		chat_key: chat_key.to_owned(),
		persist,
		target: matches(&read.message_id)?,
		reply_to: read.reply_to.as_deref().map(matches).transpose()?.unwrap_or_default(),
	}))
}

fn stored_message_at(
	conn: &Connection,
	chat_key: &str,
	stored_id: &str,
) -> Result<Option<ChatStoredMessage>, ChatStoreError> {
	let author: Option<i64> = conn
		.query_row(
			r#"SELECT author
			   FROM chat_messages
			   WHERE chat_key = ?1 AND stored_id = ?2"#,
			params![chat_key, stored_id],
			|row| row.get(0),
		)
		.optional()?;
	author
		.map(|author| {
			Ok(ChatStoredMessage {
				stored_id: stored_id.to_owned(),
				author: author_from_code(author)?,
			})
		})
		.transpose()
}

const EDIT_MESSAGE: &str = r#"
	UPDATE chat_messages
	SET revision_body = ?1, revision_edited_at = ?2, body = ?3, body_kind = ?4,
	    searchable_content = ?5, edited_at = ?6
	WHERE chat_key = ?7 AND stored_id = ?8
"#;

fn apply_feed_write(
	conn: &Connection,
	room: &RoomRow,
	write: ChatFeedWrite,
	update: &ChatFeedUpdate,
) -> Result<(), ChatStoreError> {
	match write {
		ChatFeedWrite::Insert { stored_id, reply_to } => {
			let ChatFeedUpdate::New(message) = update else {
				return Err(ChatStoreError::InvalidData {
					reason: "an insert needs a new message update".into(),
				});
			};
			let reply_to_pending = pending_quote(reply_to.as_deref(), message);
			let (body_bytes, body_kind, searchable) = encode_body_parts(&message.body);
			let order = next_order(conn)?;
			conn.execute(
				"INSERT INTO chat_messages (stored_id, chat_key, room_id, author, origin_participant_id, timestamp, body, body_kind, searchable_content, status, reply_to, edited_at, request, unread, order_seq, revision_body, revision_edited_at, reply_to_pending) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 1, ?14, NULL, NULL, ?15)",
				params![
					stored_id,
					room.chat_key,
					room.room_id,
					author_code(ChatMessageAuthor::Product),
					message.origin.participant_id,
					to_i64(message.timestamp),
					body_bytes,
					body_kind,
					searchable,
					status_code(message.status),
					reply_to,
					message.edited_at.map(to_i64),
					i64::from(message.request),
					order,
					reply_to_pending,
				],
			)?;
			conn.execute(
				r#"
					UPDATE chat_messages
					SET reply_to = ?1, reply_to_pending = NULL
					WHERE chat_key = ?2 AND reply_to_pending = ?3
				"#,
				params![stored_id, room.chat_key, message.message_id],
			)?;
			Ok(())
		},
		ChatFeedWrite::Edit { stored_id, edited_at } => {
			let ChatFeedUpdate::Edited { body, .. } = update else {
				return Err(ChatStoreError::InvalidData {
					reason: "an edit needs an edited update".into(),
				});
			};
			let current = load_message_row(conn, &room.chat_key, &stored_id)?
				.ok_or(ChatStoreError::UnknownMessage)?;
			let (body_bytes, body_kind, searchable) = encode_body_parts(body);
			let updated = conn.execute(
				EDIT_MESSAGE,
				params![
					current.body,
					current.edited_at.map(to_i64),
					body_bytes,
					body_kind,
					searchable,
					to_i64(edited_at),
					room.chat_key,
					stored_id,
				],
			)?;
			if updated == 0 {
				return Err(ChatStoreError::UnknownMessage);
			}
			Ok(())
		},
		ChatFeedWrite::Replace { stored_id, reply_to } => {
			let ChatFeedUpdate::Replaced(message) = update else {
				return Err(ChatStoreError::InvalidData {
					reason: "a replace needs a replaced update".into(),
				});
			};
			let reply_to_pending = pending_quote(reply_to.as_deref(), message);
			let (body_bytes, body_kind, searchable) = encode_body_parts(&message.body);
			let updated = conn.execute(
				"UPDATE chat_messages SET body = ?1, body_kind = ?2, searchable_content = ?3, reply_to = ?4, reply_to_pending = ?5 WHERE chat_key = ?6 AND stored_id = ?7",
				params![
					body_bytes,
					body_kind,
					searchable,
					reply_to,
					reply_to_pending,
					room.chat_key,
					stored_id,
				],
			)?;
			if updated == 0 {
				return Err(ChatStoreError::UnknownMessage);
			}
			Ok(())
		},
		ChatFeedWrite::PlaceReaction { stored_id, participant_id, emoji } => {
			ensure_message_in_room(conn, &room.chat_key, &stored_id)?;
			let seen = if participant_id == "user" { 1 } else { 0 };
			conn.execute(
				r#"INSERT OR IGNORE INTO chat_message_reactions (stored_id, participant_id, emoji, seen)
				   VALUES (?1, ?2, ?3, ?4)"#,
				params![stored_id, participant_id, emoji, seen],
			)?;
			Ok(())
		},
		ChatFeedWrite::RemoveReaction { stored_id, participant_id, emoji } => {
			ensure_message_in_room(conn, &room.chat_key, &stored_id)?;
			conn.execute(
				r#"DELETE FROM chat_message_reactions
				   WHERE stored_id = ?1 AND participant_id = ?2 AND emoji = ?3"#,
				params![stored_id, participant_id, emoji],
			)?;
			Ok(())
		},
		ChatFeedWrite::SetStatus { stored_id, status } => {
			ensure_message_in_room(conn, &room.chat_key, &stored_id)?;
			advance_status(conn, &stored_id, status)?;
			Ok(())
		},
		ChatFeedWrite::Delete { stored_id } => {
			let deleted = conn.execute(
				r#"DELETE FROM chat_messages
				   WHERE chat_key = ?1 AND stored_id = ?2"#,
				params![room.chat_key, stored_id],
			)?;
			if deleted == 0 {
				return Err(ChatStoreError::UnknownMessage);
			}
			Ok(())
		},
		ChatFeedWrite::Nothing => Ok(()),
	}
}

fn ensure_message_in_room(
	conn: &Connection,
	chat_key: &str,
	stored_id: &str,
) -> Result<(), ChatStoreError> {
	if message_in_room(conn, chat_key, stored_id)? {
		Ok(())
	} else {
		Err(ChatStoreError::UnknownMessage)
	}
}

fn message_in_room(
	conn: &Connection,
	chat_key: &str,
	stored_id: &str,
) -> Result<bool, ChatStoreError> {
	let exists: i64 = conn.query_row(
		r#"SELECT EXISTS(
		       SELECT 1
		       FROM chat_messages
		       WHERE chat_key = ?1 AND stored_id = ?2
		   )"#,
		params![chat_key, stored_id],
		|row| row.get(0),
	)?;
	Ok(exists != 0)
}

fn message_exists(conn: &Connection, stored_id: &str) -> Result<bool, ChatStoreError> {
	let exists: i64 = conn.query_row(
		r#"SELECT EXISTS(
		       SELECT 1
		       FROM chat_messages
		       WHERE stored_id = ?1
		   )"#,
		params![stored_id],
		|row| row.get(0),
	)?;
	Ok(exists != 0)
}

/// The product's id of the message `message` quotes while the room does not
/// hold it yet: the room keeps it until that message arrives.
fn pending_quote(reply_to: Option<&str>, message: &ChatMessage) -> Option<String> {
	match (reply_to, &message.reply) {
		(None, Some(reply)) => Some(reply.message_id.clone()),
		_ => None,
	}
}

/// Only a registration by the originating runtime routes the action.
fn routing_owner(origin: Option<UserActionOrigin>, room: &RoomRow) -> Option<UserActionOrigin> {
	origin.filter(|origin| origin.worker.is_some() && room.user_actions_owner == origin.owner)
}

/// A routed user action or a local change that supersedes pending undos.
fn pending_actions(
	origin: Option<UserActionOrigin>,
	product_id: &ProductId,
	room: &RoomRow,
	action: ChatUserAction,
	undo: ChatActionUndo,
) -> Vec<PendingChatUserAction> {
	let origin = routing_owner(origin, room);
	if origin.is_none() && undo.target().is_none() {
		return Vec::new();
	}
	vec![PendingChatUserAction {
		product_id: product_id.clone(),
		request: ProductChatUserActionRequest { room_id: room.room_id.clone(), action },
		origin,
		config_generation: room.config_generation,
		undo: PendingUndo::Direct(undo),
	}]
}

/// One `Seen` user action for each message of `seen`, by stored id.
fn seen_actions(
	origin: Option<UserActionOrigin>,
	product_id: &ProductId,
	room: &RoomRow,
	seen: Vec<String>,
) -> Vec<PendingChatUserAction> {
	seen.into_iter()
		.flat_map(|stored_id| {
			let message_id = chat_product_message_id(&room.chat_key, &stored_id);
			let action = ChatUserAction::Seen { message_id };
			pending_actions(origin.clone(), product_id, room, action, ChatActionUndo::Nothing)
		})
		.collect()
}

/// The condition on a message of another participant that the user can see
/// and has not seen yet: a message the product wrote that is not an event.
const UNREAD_FROM_OTHERS: &str = "unread = 1 AND author = 1 AND body_kind != 2";

/// Stored ids of the unread messages of others up to `through_order`, or all.
fn unread_from_others(
	conn: &Connection,
	chat_key: &str,
	through_order: Option<i64>,
) -> Result<Vec<String>, ChatStoreError> {
	let sql = format!(
		r#"
			SELECT stored_id
			FROM chat_messages
			WHERE chat_key = ?1 AND {UNREAD_FROM_OTHERS} AND (?2 IS NULL OR order_seq <= ?2)
			ORDER BY order_seq ASC
		"#
	);
	let mut statement = conn.prepare(&sql)?;
	let ids = statement
		.query_map(params![chat_key, through_order], |row| row.get(0))?
		.collect::<Result<Vec<String>, _>>()?;
	Ok(ids)
}

/// Whether the message at `stored_id` is an unread message of another.
fn unread_from_another(
	conn: &Connection,
	chat_key: &str,
	stored_id: &str,
) -> Result<bool, ChatStoreError> {
	let sql = format!(
		r#"
			SELECT EXISTS(
				SELECT 1
				FROM chat_messages
				WHERE chat_key = ?1 AND stored_id = ?2 AND {UNREAD_FROM_OTHERS}
			)
		"#
	);
	let found: i64 = conn.query_row(&sql, params![chat_key, stored_id], |row| row.get(0))?;
	Ok(found != 0)
}

/// Move the status of the message at `stored_id` to `status` when that moves
/// it forward. Answers whether it changed.
fn advance_status(
	conn: &Connection,
	stored_id: &str,
	status: ChatMessageStatus,
) -> Result<bool, ChatStoreError> {
	let current: Option<i64> = conn
		.query_row(
			"SELECT status FROM chat_messages WHERE stored_id = ?1",
			params![stored_id],
			|row| row.get(0),
		)
		.optional()?;
	let Some(current) = current else {
		return Ok(false);
	};
	if !chat_status_advances(status_from_code(current)?, status) {
		return Ok(false);
	}
	conn.execute(
		"UPDATE chat_messages SET status = ?1 WHERE stored_id = ?2",
		params![status_code(status), stored_id],
	)?;
	Ok(true)
}

/// Undo one refused user action, unless something newer replaced its effect.
/// Answers whether it changed the store.
fn undo_user_action(conn: &Connection, undo: ChatActionUndo) -> Result<bool, ChatStoreError> {
	match undo {
		ChatActionUndo::FailMessage { message } => {
			advance_acted_status(conn, &message, ChatMessageStatus::Failed)
		},
		ChatActionUndo::Nothing => Ok(false),
		ChatActionUndo::RevertEdit { message, .. } |
		ChatActionUndo::RemoveReaction { message, .. } |
		ChatActionUndo::RestoreReaction { message, .. }
			if !still_stored(conn, &message)? =>
		{
			Ok(false)
		},
		ChatActionUndo::RevertEdit { message: ActedMessage { stored_id, .. }, edited_at, previous } => {
			let (body_kind, searchable) = {
				let (_, kind, searchable) = encode_body_parts(&decode_body(&previous.body)?);
				(kind, searchable)
			};
			// A later edit of the user moved the edit mark on: that edit is
			// what the message shows now.
			let reverted = conn.execute(
				r#"
					UPDATE chat_messages
					SET body = ?1, body_kind = ?2, searchable_content = ?3, edited_at = ?4,
						revision_body = ?5, revision_edited_at = ?6
					WHERE stored_id = ?7 AND edited_at = ?8
				"#,
				params![
					previous.body,
					body_kind,
					searchable,
					previous.edited_at.map(to_i64),
					previous.revision_body,
					previous.revision_edited_at.map(to_i64),
					stored_id,
					to_i64(edited_at),
				],
			)?;
			Ok(reverted > 0)
		},
		ChatActionUndo::RemoveReaction { message: ActedMessage { stored_id, .. }, emoji } => {
			let removed = conn.execute(
				"DELETE FROM chat_message_reactions WHERE stored_id = ?1 AND participant_id = 'user' AND emoji = ?2",
				params![stored_id, emoji],
			)?;
			Ok(removed > 0)
		},
		ChatActionUndo::RestoreReaction { message: ActedMessage { stored_id, .. }, emoji } => {
			let placed = conn.execute(
				"INSERT OR IGNORE INTO chat_message_reactions (stored_id, participant_id, emoji, seen) VALUES (?1, 'user', ?2, 1)",
				params![stored_id, emoji],
			)?;
			Ok(placed > 0)
		},
	}
}

/// What the user sees of a refused action, or nothing for an action the user
/// sees no change of, such as a seen mark.
fn refusal_of(
	action: &ChatUserAction,
	product_reason: Option<ProductReason>,
) -> Option<NativeChatRefusal> {
	let (message_id, action) = match action {
		ChatUserAction::NewMessage { message_id: Some(message_id), .. } => {
			(message_id, NativeChatRefusedAction::Message)
		},
		ChatUserAction::EditMessage { message_id, .. } => (message_id, NativeChatRefusedAction::Edit),
		ChatUserAction::ReactionPlaced { message_id, .. } |
		ChatUserAction::ReactionRemoved { message_id, .. } => {
			(message_id, NativeChatRefusedAction::Reaction)
		},
		_ => return None,
	};
	Some(NativeChatRefusal {
		message_id: message_id.clone(),
		action,
		reason: product_reason.map(ProductReason::into_text),
	})
}

/// The message at `stored_id` with the order it has now.
fn acted_message(conn: &Connection, stored_id: String) -> Result<ActedMessage, ChatStoreError> {
	let order = conn.query_row(
		"SELECT order_seq FROM chat_messages WHERE stored_id = ?1",
		params![stored_id],
		|row| row.get(0),
	)?;
	Ok(ActedMessage { stored_id, order })
}

/// Whether the store still holds the message an action changed, and not a
/// message it keeps again under the same id.
fn still_stored(conn: &Connection, message: &ActedMessage) -> Result<bool, ChatStoreError> {
	let found: i64 = conn.query_row(
		"SELECT EXISTS(SELECT 1 FROM chat_messages WHERE stored_id = ?1 AND order_seq = ?2)",
		params![message.stored_id, message.order],
		|row| row.get(0),
	)?;
	Ok(found != 0)
}

/// [`advance_status`] for the message an action changed, while the store
/// still holds it.
fn advance_acted_status(
	conn: &Connection,
	message: &ActedMessage,
	status: ChatMessageStatus,
) -> Result<bool, ChatStoreError> {
	if !still_stored(conn, message)? {
		return Ok(false);
	}
	advance_status(conn, &message.stored_id, status)
}

fn insert_user_message(
	conn: &Connection,
	room: &RoomRow,
	stored_id: &str,
	timestamp: u64,
	body: &ChatMessageBody,
	status: ChatMessageStatus,
	reply_to: Option<&str>,
) -> Result<i64, ChatStoreError> {
	let (body_bytes, body_kind, searchable) = encode_body_parts(body);
	let order = next_order(conn)?;
	conn.execute(
		r#"
			INSERT INTO chat_messages (
				stored_id, chat_key, room_id, author, origin_participant_id, timestamp, body,
				body_kind, searchable_content, status, reply_to, edited_at, request, unread,
				order_seq, revision_body, revision_edited_at
			)
			VALUES (?1, ?2, ?3, ?4, 'user', ?5, ?6, ?7, ?8, ?9, ?10, NULL, 0, 0, ?11, NULL, NULL)
		"#,
		params![
			stored_id,
			room.chat_key,
			room.room_id,
			author_code(ChatMessageAuthor::User),
			to_i64(timestamp),
			body_bytes,
			body_kind,
			searchable,
			status_code(status),
			reply_to,
			order,
		],
	)?;
	Ok(order)
}

fn next_order(conn: &Connection) -> Result<i64, ChatStoreError> {
	let current: i64 = conn.query_row(
		r#"SELECT next_order
		   FROM chat_meta
		   WHERE id = 1"#,
		[],
		|row| row.get(0),
	)?;
	let next = current + 1;
	conn.execute(
		r#"UPDATE chat_meta
		   SET next_order = ?1
		   WHERE id = 1"#,
		params![next],
	)?;
	Ok(next)
}

const COMMIT_REVISION: &str = r#"
	SELECT commit_revision
	FROM chat_meta
	WHERE id = 1
"#;

fn commit_revision_in(conn: &Connection) -> Result<u64, ChatStoreError> {
	let revision: i64 = conn.query_row(COMMIT_REVISION, [], |row| row.get(0))?;
	Ok(to_u64(revision))
}

fn some_commit_revision(conn: &Connection) -> Result<Option<u64>, ChatStoreError> {
	let revision: Option<i64> = conn.query_row(COMMIT_REVISION, [], |row| row.get(0)).optional()?;
	revision.map(|value| Ok(to_u64(value))).transpose()
}

fn bump_revision(conn: &Connection) -> Result<u64, ChatStoreError> {
	conn.execute(
		r#"UPDATE chat_meta
		   SET commit_revision = commit_revision + 1
		   WHERE id = 1"#,
		[],
	)?;
	commit_revision_in(conn)
}

fn query_badge_projection(conn: &Connection) -> Result<ChatBadgeProjection, ChatStoreError> {
	let mut stmt = conn.prepare(
		r#"SELECT product_id, room_id, badge_kind, badge_count, unread_messages, contribution
		   FROM chat_badge_contributions
		   ORDER BY product_id, room_id"#,
	)?;
	let rooms = stmt
		.query_map([], |row| {
			Ok((
				row.get::<_, String>(0)?,
				row.get::<_, String>(1)?,
				row.get::<_, i64>(2)?,
				row.get::<_, i64>(3)?,
				row.get::<_, i64>(4)?,
				row.get::<_, i64>(5)?,
			))
		})?
		.collect::<Result<Vec<_>, _>>()?;
	let mut total = 0u64;
	let mut projections = Vec::with_capacity(rooms.len());
	for (product_id, room_id, badge_kind, badge_count, unread_messages, contribution) in rooms {
		let product =
			ProductId::from_str(&product_id).map_err(|error| ChatStoreError::InvalidData {
				reason: format!("stored product id {product_id:?}: {error}"),
			})?;
		let badge_kind = room_badge_kind(badge_kind)?;
		let unread_messages = to_u32(unread_messages);
		let badge_count = to_u32(badge_count);
		let contribution = to_u32(contribution);
		total = total.saturating_add(u64::from(contribution));
		projections.push(ChatRoomBadgeProjection {
			product_id: product,
			room_id,
			badge_kind,
			badge_count,
			unread_messages,
			contribution,
		});
	}
	Ok(ChatBadgeProjection { total, rooms: projections })
}

fn badge_columns(preview: &ChatRoomPreview) -> (i64, i64) {
	match &preview.badge {
		None => (0, 0),
		Some(ChatRoomBadge::UnreadCount { count }) => (1, i64::from(*count)),
		Some(ChatRoomBadge::Image { .. }) => (2, 0),
	}
}

#[must_use]
#[derive(Debug, thiserror::Error)]
enum UnsupportedMessage {
	#[error("this host cannot store a rich text message")]
	RichText,
	#[error("this host cannot store an actions message")]
	Actions,
	#[error("this host cannot store a file message")]
	File,
	#[error("this host cannot store a reaction message")]
	Reaction,
	#[error("this host cannot store a reaction removal message")]
	ReactionRemoved,
}

fn post_message_body(
	content: ChatMessageContent,
	alt: Option<String>,
) -> Result<ChatMessageBody, UnsupportedMessage> {
	match content {
		ChatMessageContent::Text { text } => Ok(ChatMessageBody::Text { text }),
		ChatMessageContent::Custom(custom) => Ok(ChatMessageBody::Custom {
			message: truapi::latest::ChatCustomBody {
				message_type: custom.message_type,
				payload: custom.payload,
			},
			alt,
		}),
		ChatMessageContent::RichText(_) => Err(UnsupportedMessage::RichText),
		ChatMessageContent::Actions(_) => Err(UnsupportedMessage::Actions),
		ChatMessageContent::File(_) => Err(UnsupportedMessage::File),
		ChatMessageContent::Reaction(_) => Err(UnsupportedMessage::Reaction),
		ChatMessageContent::ReactionRemoved(_) => Err(UnsupportedMessage::ReactionRemoved),
	}
}

fn encode_body_parts(body: &ChatMessageBody) -> (Vec<u8>, i64, String) {
	let kind = match body {
		ChatMessageBody::Text { .. } => 0,
		ChatMessageBody::RichText { .. } => 1,
		ChatMessageBody::Event(_) => 2,
		ChatMessageBody::Call(_) => 3,
		ChatMessageBody::Payment(_) => 4,
		ChatMessageBody::Custom { .. } => 5,
	};
	let searchable = match body {
		ChatMessageBody::Text { text } => text.clone(),
		ChatMessageBody::RichText { text, .. } => text.clone().unwrap_or_default(),
		ChatMessageBody::Custom { alt, .. } => alt.clone().unwrap_or_default(),
		ChatMessageBody::Event(_) | ChatMessageBody::Call(_) | ChatMessageBody::Payment(_) => {
			String::new()
		},
	};
	(body.encode(), kind, searchable)
}

fn decode_body(bytes: &[u8]) -> Result<ChatMessageBody, ChatStoreError> {
	ChatMessageBody::decode_all(&mut &bytes[..]).map_err(|error| ChatStoreError::InvalidData {
		reason: format!("stored message body: {error}"),
	})
}

fn author_code(author: ChatMessageAuthor) -> i64 {
	match author {
		ChatMessageAuthor::User => 0,
		ChatMessageAuthor::Product => 1,
		ChatMessageAuthor::Other => 2,
	}
}

fn author_from_code(code: i64) -> Result<ChatMessageAuthor, ChatStoreError> {
	match code {
		0 => Ok(ChatMessageAuthor::User),
		1 => Ok(ChatMessageAuthor::Product),
		2 => Ok(ChatMessageAuthor::Other),
		other => {
			Err(ChatStoreError::InvalidData { reason: format!("unknown message author {other}") })
		},
	}
}

fn status_code(status: ChatMessageStatus) -> i64 {
	match status {
		ChatMessageStatus::Preparing => 0,
		ChatMessageStatus::Sent => 1,
		ChatMessageStatus::Delivered => 2,
		ChatMessageStatus::Read => 3,
		ChatMessageStatus::Failed => 4,
	}
}

fn status_from_code(code: i64) -> Result<ChatMessageStatus, ChatStoreError> {
	match code {
		0 => Ok(ChatMessageStatus::Preparing),
		1 => Ok(ChatMessageStatus::Sent),
		2 => Ok(ChatMessageStatus::Delivered),
		3 => Ok(ChatMessageStatus::Read),
		4 => Ok(ChatMessageStatus::Failed),
		other => {
			Err(ChatStoreError::InvalidData { reason: format!("unknown message status {other}") })
		},
	}
}

/// Import one native product room inside the caller's write transaction.
/// Answers whether this call stored the room; `false` means the room was
/// imported before and nothing changed.
fn import_room_in(conn: &Connection, room: ImportedProductRoom) -> Result<bool, ChatStoreError> {
	let ImportedProductRoom { product_id, room_id, name, icon, mut footer, created_at, messages } =
		room;
	if room_id.is_empty() {
		return Err(ChatStoreError::InvalidData { reason: "room id must not be empty".into() });
	}
	if name.is_empty() {
		return Err(ChatStoreError::InvalidData { reason: "room name must not be empty".into() });
	}
	let already_imported: i64 =
		conn.query_row(ROOM_IMPORTED, params![product_id.as_str(), room_id], |row| row.get(0))?;
	if already_imported != 0 {
		return Ok(false);
	}
	if matches!(legacy_room_block_retryable(conn, &product_id, &room_id)?, Some(false)) {
		return Ok(false);
	}
	if load_room(conn, &product_id, &room_id)?.is_some() {
		return Err(ChatStoreError::ImportConflict {
			reason: format!("room {room_id} already exists in the store and was not imported"),
		});
	}

	if let ChatRoomFooter::Card(card) = &mut footer {
		card.message_type =
			crate::platform::validate_chat_custom_type(&card.message_type, &card.payload)
				.map_err(|error| ChatStoreError::InvalidData { reason: error.to_string() })?;
	}
	let chat_key = product_chat_key(&product_id, &room_id);
	let importable = |body: &ChatMessageBody| {
		matches!(body, ChatMessageBody::Text { .. } | ChatMessageBody::Custom { .. })
	};
	let mut message_ids = BTreeSet::new();
	for message in &messages {
		if message.message_id.is_empty() {
			return Err(ChatStoreError::InvalidData {
				reason: "message id must not be empty".into(),
			});
		}
		if message.origin_participant_id.is_empty() {
			return Err(ChatStoreError::InvalidData {
				reason: format!("message {} has no origin participant", message.message_id),
			});
		}
		if chat_product_message_id(&chat_key, &message.message_id) != message.message_id {
			return Err(ChatStoreError::InvalidData {
				reason: format!(
					"message id {} starts with its room's stored id prefix and would change on the wire",
					message.message_id
				),
			});
		}
		if !message_ids.insert(message.message_id.as_str()) {
			return Err(ChatStoreError::ImportConflict {
				reason: format!("message id {} appears twice in the room", message.message_id),
			});
		}
		if message_exists(conn, &message.message_id)? {
			return Err(ChatStoreError::ImportConflict {
				reason: format!("message id {} is already stored", message.message_id),
			});
		}
		if !importable(&message.body) {
			return Err(ChatStoreError::InvalidData {
				reason: format!(
					"message {} has a body kind the store does not import",
					message.message_id
				),
			});
		}
		if let Some(revision) = &message.revision {
			let Some(edited_at) = message.edited_at else {
				return Err(ChatStoreError::InvalidData {
					reason: format!(
						"message {} has an earlier revision but no edit mark",
						message.message_id
					),
				});
			};
			if !importable(&revision.body) {
				return Err(ChatStoreError::InvalidData {
					reason: format!(
						"message {} has a revision body kind the store does not import",
						message.message_id
					),
				});
			}
			if revision
				.edited_at
				.is_some_and(|revision_edited_at| revision_edited_at > edited_at)
			{
				return Err(ChatStoreError::InvalidData {
					reason: format!(
						"message {} has a revision edited after its last edit",
						message.message_id
					),
				});
			}
		}
		let mut reactions = BTreeSet::new();
		for reaction in &message.reactions {
			if reaction.participant_id.is_empty() || reaction.emoji.is_empty() {
				return Err(ChatStoreError::InvalidData {
					reason: format!("message {} has an empty reaction", message.message_id),
				});
			}
			if !reactions.insert((reaction.participant_id.as_str(), reaction.emoji.as_str())) {
				return Err(ChatStoreError::InvalidData {
					reason: format!(
						"message {} has the same reaction of one participant twice",
						message.message_id
					),
				});
			}
		}
	}
	for message in &messages {
		if let Some(reply_to) = &message.reply_to &&
			!message_ids.contains(reply_to.as_str())
		{
			return Err(ChatStoreError::InvalidData {
				reason: format!(
					"message {} replies to a message outside the room: {reply_to}",
					message.message_id
				),
			});
		}
	}

	let mut ordered: Vec<&ImportedChatMessage> = messages.iter().collect();
	ordered.sort_by_key(|message| (message.order, message.timestamp, message.message_id.as_str()));

	let now = to_i64(current_unix_millis());
	let created_at = to_i64(created_at);
	let icon_bytes = icon.as_ref().map(Encode::encode);
	let footer_bytes = match footer {
		ChatRoomFooter::TextInput => None,
		footer => Some(footer.encode()),
	};
	conn.execute(
		r#"INSERT INTO chat_rooms (
		       product_id, room_id, chat_key, name, icon, description, placeholder,
		       footer, config, config_generation, preview, badge_kind, badge_count,
		       created_at, updated_at
		   )
		   VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, ?6, NULL, 0, NULL, 0, 0, ?7, ?7)"#,
		params![product_id.as_str(), room_id, chat_key, name, icon_bytes, footer_bytes, created_at],
	)?;
	for message in ordered {
		let (body_bytes, body_kind, searchable) = encode_body_parts(&message.body);
		let order = next_order(conn)?;
		let revision_body = message.revision.as_ref().map(|revision| revision.body.encode());
		let revision_edited_at =
			message.revision.as_ref().and_then(|revision| revision.edited_at).map(to_i64);
		conn.execute(
			r#"INSERT INTO chat_messages (
			       stored_id, chat_key, room_id, author, origin_participant_id, timestamp,
			       body, body_kind, searchable_content, status, reply_to, edited_at,
			       request, unread, order_seq, revision_body, revision_edited_at
			   )
			   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0, ?13, ?14, ?15, ?16)"#,
			params![
				message.message_id,
				chat_key,
				room_id,
				author_code(message.author),
				message.origin_participant_id,
				to_i64(message.timestamp),
				body_bytes,
				body_kind,
				searchable,
				status_code(message.status),
				message.reply_to,
				message.edited_at.map(to_i64),
				i64::from(message.unread),
				order,
				revision_body,
				revision_edited_at,
			],
		)?;
		for reaction in &message.reactions {
			let seen = i64::from(reaction.seen || reaction.participant_id == "user");
			conn.execute(
				r#"INSERT INTO chat_message_reactions (stored_id, participant_id, emoji, seen)
				   VALUES (?1, ?2, ?3, ?4)"#,
				params![message.message_id, reaction.participant_id, reaction.emoji, seen],
			)?;
		}
	}
	conn.execute(
		r#"INSERT INTO chat_imported_rooms (product_id, room_id, imported_at)
		   VALUES (?1, ?2, ?3)"#,
		params![product_id.as_str(), room_id, now],
	)?;
	conn.execute(
		r#"DELETE FROM chat_legacy_room_blocks
		   WHERE product_id = ?1 AND room_id = ?2 AND retryable = 1"#,
		params![product_id.as_str(), room_id],
	)?;
	bump_revision(conn)?;
	Ok(true)
}

fn product_chat_key(product_id: &ProductId, room_id: &str) -> String {
	format!(
		"product:{}:{}:{}:{room_id}",
		product_id.as_str().len(),
		product_id.as_str(),
		room_id.len()
	)
}

fn new_message_id() -> String {
	format!("message-{}", nanoid::nanoid!())
}

fn escape_like(input: &str) -> String {
	input.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

fn open_read_only(path: &Path) -> Result<Connection, ChatStoreError> {
	let conn = Connection::open_with_flags(
		path,
		OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
	)?;
	conn.busy_timeout(BUSY_TIMEOUT)?;
	Ok(conn)
}

fn store_error(error: ChatStoreError) -> GenericError {
	GenericError { reason: error.to_string() }
}

fn count_u32(value: usize) -> u32 {
	u32::try_from(value).unwrap_or(u32::MAX)
}

fn to_i64(value: u64) -> i64 {
	i64::try_from(value).unwrap_or(i64::MAX)
}

fn to_u64(value: i64) -> u64 {
	u64::try_from(value).unwrap_or_default()
}

fn to_u32(value: i64) -> u32 {
	u32::try_from(value.max(0)).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
