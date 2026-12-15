//! The chat room rules that a host reaching the core through bytes calls, as
//! the web host does through WASM.

use crate::latest::ChatRoomConfig;
use parity_scale_codec::{Decode, DecodeAll, Encode};

use super::{ChatDeclarationsLayout, ChatHostRoomSupport, ChatRoomConfigDecision, room};

/// One call of a rule, with the arguments of its function.
///
/// The indices are the SCALE indices a caller encodes, kept from the first
/// layout that numbered every rule. Never reuse or renumber one: 3 and 4
/// named the feed rules, which the core now runs itself, and 6 named the
/// delete decision, which a host now makes itself.
#[derive(Decode)]
enum ChatRoomRuleCall {
	/// [`room::chat_room_config_decision`].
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
}

/// The answer to a [`ChatRoomRuleCall`], with the index of its call.
#[derive(Encode)]
enum ChatRoomRuleAnswer {
	/// For `DecideRoomConfig`.
	#[codec(index = 5)]
	DecideRoomConfig(ChatRoomConfigDecision),
}

impl ChatRoomRuleCall {
	/// Run the rule this call names, and answer in the variant of the call.
	fn answer(self) -> ChatRoomRuleAnswer {
		match self {
			Self::DecideRoomConfig { stored, requested, support, layout } => {
				ChatRoomRuleAnswer::DecideRoomConfig(room::chat_room_config_decision(
					stored, requested, support, layout,
				))
			},
		}
	}
}

/// Run one SCALE-encoded rule call and answer its SCALE-encoded answer.
///
/// The one call is `DecideRoomConfig` (index 5), with the arguments of its
/// function in order. The answer carries the result under the index of its
/// call. `None` when `call` is not exactly one such call.
pub fn answer_chat_room_rule_call(call: &[u8]) -> Option<Vec<u8>> {
	let call = ChatRoomRuleCall::decode_all(&mut &call[..]).ok()?;
	Some(call.answer().encode())
}

#[cfg(test)]
mod tests;
