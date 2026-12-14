//! The rules of a room: its configuration, its deletion and its policy.

use crate::latest::{ChatRoomConfig, ChatRoomFooter};
use parity_scale_codec::{Decode, Encode};

use super::declarations::{
	ChatDeclarationsLayout, decode_chat_room_config, encode_chat_room_config,
};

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
pub fn decide_chat_room_config(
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
	let current = stored.and_then(decode_chat_room_config).unwrap_or_default();
	if current == requested {
		return ChatRoomConfigDecision::Unchanged;
	}
	ChatRoomConfigDecision::Store {
		discard_history: current.product_source != requested.product_source,
		config: encode_chat_room_config(requested, layout),
	}
}

/// What a host does with `delete_room`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatRoomDeleteDecision {
	/// Delete the room with its messages or cached pages, their reactions,
	/// revisions and unread marks, its declarations and its footer, and close
	/// its screen, in one transaction. Answer `Applied`.
	Delete,
	/// The product hosts no room with this id. Change nothing, also for a
	/// room of another product with the same id, and answer `Applied`.
	NothingToDelete,
}

/// Decide `delete_room`. `hosted_by_product` is whether the calling product
/// hosts a room with this id.
///
/// The core refuses a room the product takes part in as a bot before it
/// calls the host.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn decide_chat_room_delete(hosted_by_product: bool) -> ChatRoomDeleteDecision {
	if hosted_by_product {
		ChatRoomDeleteDecision::Delete
	} else {
		ChatRoomDeleteDecision::NothingToDelete
	}
}

/// What a room offers, from the declarations of its product and the host
/// defaults.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatRoomPolicy {
	/// The configuration that applies: the declared one, or the default.
	pub config: ChatRoomConfig,
	/// The product keeps the messages, so the host tells it which message
	/// the user saw with a `Seen` user action.
	pub reports_seen: bool,
	/// The room shows the host's text input, so the user can write, reply
	/// and react. An empty footer and a card take its place.
	pub shows_input: bool,
}

/// The kind of footer a host stores for a room, without the card itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatRoomFooterKind {
	/// `ChatRoomFooter::TextInput`.
	TextInput,
	/// `ChatRoomFooter::Empty`.
	Empty,
	/// `ChatRoomFooter::Card`.
	Card,
}

/// What a host stores for `set_room_footer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatRoomFooterWrite {
	/// Remove the stored footer: the room shows the default, the text input.
	Clear,
	/// Store the footer.
	Store,
}

/// The policy of a room from its stored configuration bytes and the kind of
/// its stored footer. `None` for either uses the default: the host stores
/// the messages, and the room shows the text input.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn chat_room_policy(
	stored_config: Option<Vec<u8>>,
	footer: Option<ChatRoomFooterKind>,
) -> ChatRoomPolicy {
	let config = stored_config.and_then(decode_chat_room_config).unwrap_or_default();
	ChatRoomPolicy {
		reports_seen: config.product_source,
		shows_input: matches!(footer, None | Some(ChatRoomFooterKind::TextInput)),
		config,
	}
}

/// The kind of a footer that `set_room_footer` sets.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn chat_room_footer_kind(footer: ChatRoomFooter) -> ChatRoomFooterKind {
	match footer {
		ChatRoomFooter::TextInput => ChatRoomFooterKind::TextInput,
		ChatRoomFooter::Empty => ChatRoomFooterKind::Empty,
		ChatRoomFooter::Card(_) => ChatRoomFooterKind::Card,
	}
}

/// What a host stores for a footer of `kind`. The text input is the default,
/// so a host keeps no entry for it.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn chat_room_footer_write(kind: ChatRoomFooterKind) -> ChatRoomFooterWrite {
	match kind {
		ChatRoomFooterKind::TextInput => ChatRoomFooterWrite::Clear,
		ChatRoomFooterKind::Empty | ChatRoomFooterKind::Card => ChatRoomFooterWrite::Store,
	}
}

/// Whether a room shows its placeholder: it has one, and it holds no
/// message.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn chat_room_shows_placeholder(has_placeholder: bool, holds_messages: bool) -> bool {
	has_placeholder && !holds_messages
}

#[cfg(test)]
mod tests;
