//! The bytes a host stores for the declarations of a room.
//!
//! A host keeps the configuration and the preview of a room as opaque bytes
//! and reads them back through these functions, so the layout lives in one
//! place. Bytes that do not decode read as "not declared": the room falls
//! back to the host defaults until the product declares again.

use crate::latest::{ChatRoomConfig, ChatRoomPreview};
use parity_scale_codec::{DecodeAll, Encode};

/// The version byte in front of a stored preview. Bytes that start with
/// another byte are not a preview.
const PREVIEW_VERSION: u8 = 3;

/// The bytes to store for the configuration of a room: the SCALE value of
/// `ChatRoomConfig`. It never fails. A host gets the bytes from
/// [`chat_room_config_decision`](super::chat_room_config_decision).
pub fn encode_chat_room_config(config: ChatRoomConfig) -> Vec<u8> {
	config.encode()
}

/// The configuration that stored bytes hold, or `None` when they hold none.
///
/// Bytes that are not exactly one configuration, such as a truncated row,
/// read as `None`: the room has the default configuration until the product
/// declares it again.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn decode_chat_room_config(bytes: Vec<u8>) -> Option<ChatRoomConfig> {
	ChatRoomConfig::decode_all(&mut bytes.as_slice()).ok()
}

/// The bytes to store for the preview of a room: a version byte, then the
/// SCALE value of `ChatRoomPreview`.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn encode_chat_room_preview(preview: ChatRoomPreview) -> Vec<u8> {
	let mut bytes = vec![PREVIEW_VERSION];
	preview.encode_to(&mut bytes);
	bytes
}

/// The preview that stored bytes hold, or `None` when they hold none.
///
/// Bytes without the version byte, or that are not exactly one preview after
/// it, read as `None`: the room shows what the host holds until the product
/// declares a preview again.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn decode_chat_room_preview(bytes: Vec<u8>) -> Option<ChatRoomPreview> {
	match bytes.split_first() {
		Some((&PREVIEW_VERSION, mut value)) => ChatRoomPreview::decode_all(&mut value).ok(),
		_ => None,
	}
}

#[cfg(test)]
mod tests;
