use std::path::PathBuf;

use futures::{channel::mpsc, executor::block_on};
use parity_scale_codec::Encode;
use rusqlite::params;
use truapi::latest::{
	ChatCustomBody, ChatCustomMessage, ChatFeedUpdate, ChatFile, ChatIconChange, ChatMessage,
	ChatMessageBody, ChatMessageContent, ChatMessageOrigin, ChatMessageStatus, ChatPreviewMessage,
	ChatReactionSummary, ChatReply, ChatRoomBadge, ChatRoomConfig, ChatRoomFooter,
	ChatRoomMetadata, ChatRoomPreview, ChatRoomRegistrationStatus, GenericError,
	HostChatCreateRoomError, HostChatCreateRoomRequest, HostChatDeleteRoomRequest,
	HostChatPostMessageError, HostChatPostMessageRequest, HostChatSetRoomFooterRequest,
	HostChatSetRoomMetadataRequest, HostChatSetRoomPreviewRequest, HostChatUpdateFeedError,
	HostChatUpdateFeedRequest, ImageSource,
};

use super::{dao::product_chat_key, error::store_error, *};
use crate::{
	ProductId, Spawner,
	host_internal::chat_store::{RegisteringWorker, UserActionStore},
	host_logic::{
		chat_rooms::{ChatMessageAuthor, chat_stored_message_id, encode_chat_room_preview},
		session::SessionInfo,
	},
	platform::{
		ChatFeedOutcome, ChatPlatform, ChatRoomChangeOutcome, ChatRoomState, ProductContext,
	},
};

const ROOM: &str = "lobby";

mod outbox;
mod product_rooms;
mod user_actions;

mod database;
mod fixtures;
mod import;
mod messages;
mod rooms;

use fixtures::{
	create_room, deleted, edited, imported_message, imported_room, message, messages, new_message,
	new_reply, open_store, outbox_session, placed, product_ctx, removed, replaced, room,
	room_preview, room_request, signed_in, stored_id, update,
};
