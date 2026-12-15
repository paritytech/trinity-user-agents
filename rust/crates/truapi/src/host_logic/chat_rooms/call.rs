//! The chat room rules that a host reaching the core through bytes calls, as
//! the web host does through WASM.

use crate::latest::ChatRoomConfig;
use parity_scale_codec::{Decode, DecodeAll, Encode};

use super::{
	ChatDeclarationsLayout, ChatHostRoomSupport, ChatRoomConfigDecision, ChatRoomDeleteDecision,
	room,
};

/// One call of a rule, with the arguments of its function.
///
/// The indices are the SCALE indices a caller encodes, kept from the first
/// layout that numbered every rule. Never reuse or renumber one: 3 and 4
/// named the feed rules, which the core now runs itself.
#[derive(Decode)]
enum ChatRoomRuleCall {
	/// [`room::decide_chat_room_config`].
	#[codec(index = 5)]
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
	/// [`room::decide_chat_room_delete`].
	#[codec(index = 6)]
	DecideRoomDelete {
		/// The product hosts a room with this id.
		hosted_by_product: bool,
	},
}

/// The answer to a [`ChatRoomRuleCall`], with the index of its call.
#[derive(Encode)]
enum ChatRoomRuleAnswer {
	/// For `DecideRoomConfig`.
	#[codec(index = 5)]
	DecideRoomConfig(ChatRoomConfigDecision),
	/// For `DecideRoomDelete`.
	#[codec(index = 6)]
	DecideRoomDelete(ChatRoomDeleteDecision),
}

impl ChatRoomRuleCall {
	/// Run the rule this call names, and answer in the variant of the call.
	fn answer(self) -> ChatRoomRuleAnswer {
		match self {
			Self::DecideRoomConfig { stored, requested, support, layout } => {
				ChatRoomRuleAnswer::DecideRoomConfig(room::decide_chat_room_config(
					stored, requested, support, layout,
				))
			},
			Self::DecideRoomDelete { hosted_by_product } => ChatRoomRuleAnswer::DecideRoomDelete(
				room::decide_chat_room_delete(hosted_by_product),
			),
		}
	}
}

/// Run one SCALE-encoded rule call and answer its SCALE-encoded answer.
///
/// The calls are `DecideRoomConfig` (index 5) and `DecideRoomDelete` (6),
/// with the arguments of their functions in order. The answer carries the result under the index
/// of its call. `None` when `call` is not exactly one call of these.
pub fn answer_chat_room_rule_call(call: &[u8]) -> Option<Vec<u8>> {
	let call = ChatRoomRuleCall::decode_all(&mut &call[..]).ok()?;
	Some(call.answer().encode())
}

#[cfg(test)]
mod tests;
