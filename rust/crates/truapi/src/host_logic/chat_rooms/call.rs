//! Every rule of this module as one SCALE call, for a host that reaches the
//! core through bytes, such as the web host through WASM.

use crate::latest::{ChatFeedUpdate, ChatRoomConfig, ChatRoomFooter, ChatRoomPreview};
use parity_scale_codec::{Decode, Encode};

use super::{
	ChatDeclarationsLayout, ChatFeedDecision, ChatFeedFacts, ChatFeedLookup, ChatHostRoomSupport,
	ChatListOrderKey, ChatListRow, ChatListRowFacts, ChatRoomConfigDecision,
	ChatRoomDeleteDecision, ChatRoomFooterKind, ChatRoomFooterWrite, ChatRoomPolicy,
	chat_feed_lookup, chat_list_order, chat_list_row, chat_product_message_id,
	chat_room_footer_kind, chat_room_footer_write, chat_room_policy, chat_room_shows_placeholder,
	chat_stored_message_candidates, chat_stored_message_id, decide_chat_feed_update,
	decide_chat_room_config, decide_chat_room_delete, decode_chat_room_config,
	decode_chat_room_preview, encode_chat_room_config, encode_chat_room_preview,
};

/// One call of a rule, with the arguments of its function.
///
/// The variant order is the SCALE index a caller encodes. Add a variant after
/// the last one.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum ChatRoomRuleCall {
	/// [`chat_stored_message_id`].
	StoredMessageId {
		/// The text form of the chat id.
		chat_key: String,
		/// The product's message id.
		message_id: String,
	},
	/// [`chat_product_message_id`].
	ProductMessageId {
		/// The text form of the chat id.
		chat_key: String,
		/// The stored id.
		stored_id: String,
	},
	/// [`chat_stored_message_candidates`].
	StoredMessageCandidates {
		/// The text form of the chat id.
		chat_key: String,
		/// The product's message id.
		message_id: String,
	},
	/// [`chat_feed_lookup`].
	FeedLookup {
		/// The text form of the chat id.
		chat_key: String,
		/// The update.
		update: ChatFeedUpdate,
	},
	/// [`decide_chat_feed_update`].
	DecideFeedUpdate {
		/// The lookup of the update.
		lookup: ChatFeedLookup,
		/// The facts the host read.
		facts: ChatFeedFacts,
	},
	/// [`decide_chat_room_config`].
	DecideRoomConfig {
		/// The stored configuration bytes.
		stored: Option<Vec<u8>>,
		/// The configuration of the request.
		requested: ChatRoomConfig,
		/// What the host can keep.
		support: ChatHostRoomSupport,
		/// The layout of the host.
		layout: ChatDeclarationsLayout,
	},
	/// [`decide_chat_room_delete`].
	DecideRoomDelete {
		/// The product hosts a room with this id.
		hosted_by_product: bool,
	},
	/// [`encode_chat_room_config`].
	EncodeRoomConfig {
		/// The configuration.
		config: ChatRoomConfig,
		/// The layout.
		layout: ChatDeclarationsLayout,
	},
	/// [`decode_chat_room_config`].
	DecodeRoomConfig {
		/// The stored bytes.
		bytes: Vec<u8>,
	},
	/// [`encode_chat_room_preview`].
	EncodeRoomPreview {
		/// The preview.
		preview: ChatRoomPreview,
		/// The layout.
		layout: ChatDeclarationsLayout,
	},
	/// [`decode_chat_room_preview`].
	DecodeRoomPreview {
		/// The stored bytes.
		bytes: Vec<u8>,
		/// The layout.
		layout: ChatDeclarationsLayout,
	},
	/// [`chat_room_policy`].
	RoomPolicy {
		/// The stored configuration bytes.
		stored_config: Option<Vec<u8>>,
		/// The kind of the stored footer.
		footer: Option<ChatRoomFooterKind>,
	},
	/// [`chat_room_footer_kind`].
	RoomFooterKind {
		/// The footer.
		footer: ChatRoomFooter,
	},
	/// [`chat_room_footer_write`].
	RoomFooterWrite {
		/// The kind of the footer.
		kind: ChatRoomFooterKind,
	},
	/// [`chat_room_shows_placeholder`].
	RoomShowsPlaceholder {
		/// The room has a placeholder.
		has_placeholder: bool,
		/// The room holds a message.
		holds_messages: bool,
	},
	/// [`chat_list_row`].
	ListRow {
		/// The facts of the row.
		facts: ChatListRowFacts,
	},
	/// [`chat_list_order`].
	ListOrder {
		/// The keys of the rows.
		keys: Vec<ChatListOrderKey>,
	},
}

/// The answer to a [`ChatRoomRuleCall`], in the variant of the call.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum ChatRoomRuleAnswer {
	/// For `StoredMessageId`.
	StoredMessageId(String),
	/// For `ProductMessageId`.
	ProductMessageId(String),
	/// For `StoredMessageCandidates`.
	StoredMessageCandidates(Vec<String>),
	/// For `FeedLookup`.
	FeedLookup(ChatFeedLookup),
	/// For `DecideFeedUpdate`.
	DecideFeedUpdate(ChatFeedDecision),
	/// For `DecideRoomConfig`.
	DecideRoomConfig(ChatRoomConfigDecision),
	/// For `DecideRoomDelete`.
	DecideRoomDelete(ChatRoomDeleteDecision),
	/// For `EncodeRoomConfig`.
	EncodeRoomConfig(Vec<u8>),
	/// For `DecodeRoomConfig`.
	DecodeRoomConfig(Option<ChatRoomConfig>),
	/// For `EncodeRoomPreview`.
	EncodeRoomPreview(Vec<u8>),
	/// For `DecodeRoomPreview`.
	DecodeRoomPreview(Option<Box<ChatRoomPreview>>),
	/// For `RoomPolicy`.
	RoomPolicy(ChatRoomPolicy),
	/// For `RoomFooterKind`.
	RoomFooterKind(ChatRoomFooterKind),
	/// For `RoomFooterWrite`.
	RoomFooterWrite(ChatRoomFooterWrite),
	/// For `RoomShowsPlaceholder`.
	RoomShowsPlaceholder(bool),
	/// For `ListRow`.
	ListRow(Box<ChatListRow>),
	/// For `ListOrder`.
	ListOrder(Vec<u32>),
}

impl ChatRoomRuleCall {
	/// Run the rule this call names.
	pub fn answer(self) -> ChatRoomRuleAnswer {
		use ChatRoomRuleAnswer as Answer;

		match self {
			Self::StoredMessageId { chat_key, message_id } => {
				Answer::StoredMessageId(chat_stored_message_id(&chat_key, &message_id))
			},
			Self::ProductMessageId { chat_key, stored_id } => {
				Answer::ProductMessageId(chat_product_message_id(&chat_key, &stored_id))
			},
			Self::StoredMessageCandidates { chat_key, message_id } => {
				Answer::StoredMessageCandidates(chat_stored_message_candidates(
					&chat_key,
					&message_id,
				))
			},
			Self::FeedLookup { chat_key, update } => {
				Answer::FeedLookup(chat_feed_lookup(&chat_key, update))
			},
			Self::DecideFeedUpdate { lookup, facts } => {
				Answer::DecideFeedUpdate(decide_chat_feed_update(lookup, facts))
			},
			Self::DecideRoomConfig { stored, requested, support, layout } => {
				Answer::DecideRoomConfig(decide_chat_room_config(
					stored, requested, support, layout,
				))
			},
			Self::DecideRoomDelete { hosted_by_product } => {
				Answer::DecideRoomDelete(decide_chat_room_delete(hosted_by_product))
			},
			Self::EncodeRoomConfig { config, layout } => {
				Answer::EncodeRoomConfig(encode_chat_room_config(config, layout))
			},
			Self::DecodeRoomConfig { bytes } => {
				Answer::DecodeRoomConfig(decode_chat_room_config(bytes))
			},
			Self::EncodeRoomPreview { preview, layout } => {
				Answer::EncodeRoomPreview(encode_chat_room_preview(preview, layout))
			},
			Self::DecodeRoomPreview { bytes, layout } => {
				Answer::DecodeRoomPreview(decode_chat_room_preview(bytes, layout).map(Box::new))
			},
			Self::RoomPolicy { stored_config, footer } => {
				Answer::RoomPolicy(chat_room_policy(stored_config, footer))
			},
			Self::RoomFooterKind { footer } => {
				Answer::RoomFooterKind(chat_room_footer_kind(footer))
			},
			Self::RoomFooterWrite { kind } => Answer::RoomFooterWrite(chat_room_footer_write(kind)),
			Self::RoomShowsPlaceholder { has_placeholder, holds_messages } => {
				Answer::RoomShowsPlaceholder(chat_room_shows_placeholder(
					has_placeholder,
					holds_messages,
				))
			},
			Self::ListRow { facts } => Answer::ListRow(Box::new(chat_list_row(facts))),
			Self::ListOrder { keys } => Answer::ListOrder(chat_list_order(keys)),
		}
	}
}

/// Run one SCALE-encoded [`ChatRoomRuleCall`] and answer the SCALE-encoded
/// [`ChatRoomRuleAnswer`], or `None` when `call` is not one complete call.
pub fn answer_chat_room_rule_call(call: &[u8]) -> Option<Vec<u8>> {
	use parity_scale_codec::DecodeAll;

	let call = ChatRoomRuleCall::decode_all(&mut &call[..]).ok()?;
	Some(call.answer().encode())
}

#[cfg(test)]
mod tests;
