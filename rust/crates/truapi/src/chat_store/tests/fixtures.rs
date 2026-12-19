//! Shared rooms, messages and database handles.

use super::{
	Arc, ChatFeedOutcome, ChatFeedUpdate, ChatMessage, ChatMessageAuthor, ChatMessageBody,
	ChatMessageOrigin, ChatMessageStatus, ChatPlatform, ChatReply, ChatRoomBadge, ChatRoomConfig,
	ChatRoomFooter, ChatRoomPreview, ChatRoomRegistrationStatus, GenericError,
	HostChatCreateRoomError, HostChatCreateRoomRequest, HostChatUpdateFeedRequest,
	ImportedChatMessage, ImportedProductRoom, NativeChatMessage, NativeChatRoom, PathBuf,
	ProductContext, ProductId, ROOM, SessionInfo, SessionState, SqliteChatStore, block_on,
	chat_stored_message_id, product_chat_key,
};

/// Use the test session with the given outbox account.
pub fn outbox_session(account: [u8; 32]) -> SessionInfo {
	SessionInfo { public_key: account, ..crate::test_support::session_info() }
}

/// Start an independent signed-in session for a store owner.
pub fn signed_in() -> Arc<SessionState> {
	let session = SessionState::new();
	session.set_session(crate::test_support::session_info());
	session
}

/// Identify the product that owns the test rooms.
pub fn product_ctx(id: &str) -> ProductContext {
	ProductContext::new(ProductId::for_test(id))
}

/// Open a fresh database and keep its directory alive for the test.
pub fn open_store() -> (tempfile::TempDir, PathBuf, SqliteChatStore) {
	let dir = tempfile::tempdir().expect("temporary directory");
	let path = dir.path().join("chat.sqlite3");
	let store = block_on(SqliteChatStore::open(&path)).expect("chat store opens");
	(dir, path, store)
}

/// Declare the shared room without an icon.
pub fn room_request(name: &str, config: ChatRoomConfig) -> HostChatCreateRoomRequest {
	HostChatCreateRoomRequest { room_id_source: ROOM.into(), name: name.into(), icon: None, config }
}

/// Declare a product room and return the platform verdict unchanged.
pub fn create_room(
	store: &SqliteChatStore,
	product: &ProductContext,
	room_id: &str,
	config: ChatRoomConfig,
) -> Result<ChatRoomRegistrationStatus, HostChatCreateRoomError> {
	block_on(ChatPlatform::create_chat_room(
		store,
		product,
		room_id.into(),
		room_request(room_id, config),
	))
}

/// Read the native projection, distinguishing absence from a failed read.
pub fn room(
	store: &SqliteChatStore,
	product: &ProductContext,
	room_id: &str,
) -> Option<NativeChatRoom> {
	block_on(store.room(&product.product_id, room_id)).expect("room reads")
}

/// Read the entire visible history in display order.
pub fn messages(
	store: &SqliteChatStore,
	product: &ProductContext,
	room_id: &str,
) -> Vec<NativeChatMessage> {
	block_on(store.messages(&product.product_id, room_id, None, None)).expect("messages read")
}

/// Apply a feed update through the store's transaction boundary.
pub fn update(
	store: &SqliteChatStore,
	product: &ProductContext,
	room_id: &str,
	update: ChatFeedUpdate,
) -> Result<ChatFeedOutcome, GenericError> {
	block_on(
		store.update_feed_atomic(
			product,
			HostChatUpdateFeedRequest { room_id: room_id.into(), update },
		),
	)
}

/// Make a sent text message with a fixed timestamp and no reactions.
pub fn message(id: &str, author: &str, text: &str) -> ChatMessage {
	ChatMessage {
		message_id: id.into(),
		origin: ChatMessageOrigin { participant_id: author.into() },
		timestamp: 1_700_000_000_000,
		body: ChatMessageBody::Text { text: text.into() },
		status: ChatMessageStatus::Sent,
		reply: None,
		edited_at: None,
		reactions: Vec::new(),
		request: false,
	}
}

/// Insert a text message through the product feed.
pub fn new_message(id: &str, author: &str, text: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::New(message(id, author, text))
}

/// Reference a message by its product id without a cached preview.
pub fn new_reply(id: &str, text: &str, reply_to: &str) -> ChatFeedUpdate {
	let mut message = message(id, "product", text);
	message.reply = Some(ChatReply { message_id: reply_to.into(), preview: None });
	ChatFeedUpdate::New(message)
}

/// Change the body at the supplied edit timestamp in milliseconds.
pub fn edited(id: &str, text: &str, edited_at: u64) -> ChatFeedUpdate {
	ChatFeedUpdate::Edited {
		message_id: id.into(),
		body: ChatMessageBody::Text { text: text.into() },
		edited_at,
	}
}

/// Replace a product message, including its optional reply target.
pub fn replaced(id: &str, text: &str, reply_to: Option<&str>) -> ChatFeedUpdate {
	let mut message = message(id, "product", text);
	message.reply = reply_to.map(|id| ChatReply { message_id: id.into(), preview: None });
	ChatFeedUpdate::Replaced(message)
}

/// Remove the given product message from the feed.
pub fn deleted(id: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::Deleted { message_id: id.into() }
}

/// Add one participant's reaction without changing other reactions.
pub fn placed(message_id: &str, participant_id: &str, emoji: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::ReactionPlaced {
		message_id: message_id.into(),
		participant_id: participant_id.into(),
		emoji: emoji.into(),
	}
}

/// Remove a single reaction by participant and emoji.
pub fn removed(message_id: &str, participant_id: &str, emoji: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::ReactionRemoved {
		message_id: message_id.into(),
		participant_id: participant_id.into(),
		emoji: emoji.into(),
	}
}

/// Make a room preview with only the badge set.
pub fn room_preview(badge: Option<ChatRoomBadge>) -> ChatRoomPreview {
	ChatRoomPreview {
		timestamp: None,
		badge,
		last_message: None,
		last_reaction: None,
		unseen_reactions: 0,
		pinned: false,
		activity: None,
	}
}

/// Resolve a product's message id in the store's room namespace.
pub fn stored_id(product: &ProductContext, room_id: &str, id: &str) -> String {
	let key = product_chat_key(&product.product_id, room_id);
	chat_stored_message_id(&key, id)
}

/// Make a read legacy message with its timestamp offset by `order` milliseconds.
pub fn imported_message(
	id: &str,
	author: ChatMessageAuthor,
	origin: &str,
	order: i64,
	body: ChatMessageBody,
) -> ImportedChatMessage {
	ImportedChatMessage {
		message_id: id.into(),
		author,
		origin_participant_id: origin.into(),
		timestamp: 1_700_000_000_000 + order as u64,
		body,
		status: ChatMessageStatus::Sent,
		reply_to: None,
		edited_at: None,
		revision: None,
		order,
		unread: false,
		reactions: Vec::new(),
	}
}

/// Supply a legacy room with a text input and the given history.
pub fn imported_room(
	product: &ProductContext,
	room_id: &str,
	messages: Vec<ImportedChatMessage>,
) -> ImportedProductRoom {
	ImportedProductRoom {
		product_id: product.product_id.clone(),
		room_id: room_id.into(),
		name: "Imported room".into(),
		icon: None,
		footer: ChatRoomFooter::TextInput,
		created_at: 1_600_000_000_000,
		messages,
	}
}
