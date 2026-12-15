//! The rule of a room's configuration.

use crate::latest::ChatRoomConfig;
use parity_scale_codec::{Decode, Encode};

use super::declarations::{self, ChatDeclarationsLayout};

/// The parts of a room configuration that a host can keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatHostRoomSupport {
	/// The host can keep a room whose product stores the messages.
	pub product_source: bool,
	/// The host can show who reacted and ask the product for it.
	pub reaction_details: bool,
}

/// What a host does with the configuration of `create_room`.
///
/// The host decides it in the transaction that creates the room or reads the
/// existing one, and writes the answer in the same transaction.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatRoomConfigDecision {
	/// The host cannot keep this configuration. It creates and changes
	/// nothing, and refuses the request with `UnsupportedConfig`.
	Unsupported,
	/// The room keeps the configuration it has. The host writes no
	/// configuration and leaves the configuration generation as it is.
	Unchanged,
	/// Store `config` as the configuration of the room and move its
	/// configuration generation on by one.
	Store {
		/// The bytes to store, in the layout of the host.
		config: Vec<u8>,
		/// `product_source` changed: also discard the stored messages or the
		/// cached pages of the room, with their reactions, revisions and
		/// unread marks, and its preview.
		discard_history: bool,
	},
}

/// Decide the configuration that `create_room` asks for.
///
/// `stored` is the configuration the host holds for the room, as stored
/// bytes: `None` for a new room or a room that declares none. A room without
/// a configuration that decodes has the default configuration, so a first
/// declaration that keeps the default changes nothing. The support check runs
/// first, so a refused request changes nothing.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn chat_room_config_decision(
	stored: Option<Vec<u8>>,
	requested: ChatRoomConfig,
	support: ChatHostRoomSupport,
	layout: ChatDeclarationsLayout,
) -> ChatRoomConfigDecision {
	let supported = (support.product_source || !requested.product_source) &&
		(support.reaction_details || !requested.reaction_details);
	if !supported {
		return ChatRoomConfigDecision::Unsupported;
	}
	let current = stored.and_then(declarations::decode_chat_room_config).unwrap_or_default();
	if current == requested {
		return ChatRoomConfigDecision::Unchanged;
	}
	ChatRoomConfigDecision::Store {
		discard_history: current.product_source != requested.product_source,
		config: declarations::encode_chat_room_config(requested, layout),
	}
}

#[cfg(test)]
mod tests;
