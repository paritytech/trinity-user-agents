//! The chat room rules that a host reaching the core through bytes calls, as
//! the web host does through WASM.

use crate::latest::{ChatFeedUpdate, ChatRoomConfig};
use parity_scale_codec::{Decode, DecodeAll, Encode};

use super::{
	ChatDeclarationsLayout, ChatFeedDecision, ChatFeedFacts, ChatHostRoomSupport,
	ChatRoomConfigDecision, PreparedChatFeedUpdate, feed, room,
};

/// One call of a rule, with the arguments of its function.
///
/// The indices are the SCALE indices a caller encodes, kept from the first
/// layout that numbered every rule. Never reuse or renumber one: index 6 is
/// retired.
#[derive(Decode)]
enum ChatRoomRuleCall {
	/// [`feed::prepare_chat_feed_update`].
	#[codec(index = 3)]
	PrepareFeedUpdate {
		/// The text form of the chat id.
		chat_key: String,
		/// The update.
		update: ChatFeedUpdate,
	},
	/// [`feed::chat_feed_decision`].
	#[codec(index = 4)]
	FeedDecision {
		/// The prepared update.
		prepared: PreparedChatFeedUpdate,
		/// The facts the host read.
		facts: ChatFeedFacts,
	},
	/// [`room::chat_room_config_decision`].
	#[codec(index = 5)]
	RoomConfigDecision {
		/// The stored configuration bytes.
		stored: Option<Vec<u8>>,
		/// The configuration of the request.
		requested: ChatRoomConfig,
		/// What the host can keep.
		support: ChatHostRoomSupport,
		/// The layout of the host.
		layout: ChatDeclarationsLayout,
	},
}

/// The answer to a [`ChatRoomRuleCall`], with the index of its call.
#[derive(Encode)]
enum ChatRoomRuleAnswer {
	/// For `PrepareFeedUpdate`.
	#[codec(index = 3)]
	PrepareFeedUpdate(PreparedChatFeedUpdate),
	/// For `FeedDecision`.
	#[codec(index = 4)]
	FeedDecision(ChatFeedDecision),
	/// For `RoomConfigDecision`.
	#[codec(index = 5)]
	RoomConfigDecision(ChatRoomConfigDecision),
}

impl ChatRoomRuleCall {
	/// Run the rule this call names, and answer in the variant of the call.
	fn answer(self) -> ChatRoomRuleAnswer {
		match self {
			Self::PrepareFeedUpdate { chat_key, update } => ChatRoomRuleAnswer::PrepareFeedUpdate(
				feed::prepare_chat_feed_update(&chat_key, update),
			),
			Self::FeedDecision { prepared, facts } => {
				ChatRoomRuleAnswer::FeedDecision(feed::chat_feed_decision(prepared, facts))
			},
			Self::RoomConfigDecision { stored, requested, support, layout } => {
				ChatRoomRuleAnswer::RoomConfigDecision(room::chat_room_config_decision(
					stored, requested, support, layout,
				))
			},
		}
	}
}

/// Run one SCALE-encoded rule call and answer its SCALE-encoded answer.
///
/// The calls are `PrepareFeedUpdate` (index 3), `FeedDecision` (4) and
/// `RoomConfigDecision` (5), with the arguments of their functions in order. The answer carries the result under the index
/// of its call. `None` when `call` is not exactly one call of these.
pub fn answer_chat_room_rule_call(call: &[u8]) -> Option<Vec<u8>> {
	let call = ChatRoomRuleCall::decode_all(&mut &call[..]).ok()?;
	Some(call.answer().encode())
}

#[cfg(test)]
mod tests;
