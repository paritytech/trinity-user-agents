//! The bytes a host stores for the declarations of a room.
//!
//! A host keeps the configuration and the preview of a room as opaque bytes
//! and reads them back through these functions, so the layout lives in one
//! place. Bytes that do not decode read as "not declared": the room falls
//! back to the host defaults until the product declares again.

use crate::{
	latest::{
		ChatPreviewMessage, ChatPreviewReaction, ChatRoomActivity, ChatRoomBadge, ChatRoomConfig,
		ChatRoomPreview, ImageSource,
	},
	platform,
};
use parity_scale_codec::{Decode, DecodeAll, Encode};

/// The version byte in front of a preview in the [`ChatDeclarationsLayout::Wire`]
/// layout. An earlier stored form of a preview starts with another byte.
const WIRE_PREVIEW_VERSION: u8 = 3;

/// The layout of the declaration bytes that a host stores.
///
/// Each host keeps the layout its store already holds, so stored rooms keep
/// their declarations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatDeclarationsLayout {
	/// The SCALE value of the wire type. A preview starts with a version
	/// byte. The iOS host stores its configuration in this layout.
	Wire,
	/// The layout of the `chat_room_declarations` table of the Android host:
	/// a configuration with five more fields written empty, and a preview
	/// with its own badge. A preview without a message has no version byte,
	/// as the first Android builds stored it. A preview with a message starts
	/// with a version byte, because those builds stored its body in the
	/// native form of the host, which this layout does not read.
	AndroidRoom,
}

/// The bytes to store for the configuration of a room.
///
/// The `Wire` layout is the SCALE value of `ChatRoomConfig`. The `AndroidRoom`
/// layout writes the five fields after it empty, as the first Android builds
/// did, so their rows stay readable. It never fails. A host gets the bytes
/// from [`chat_room_config_decision`](super::chat_room_config_decision).
pub fn encode_chat_room_config(
	config: ChatRoomConfig,
	layout: ChatDeclarationsLayout,
) -> Vec<u8> {
	match layout {
		ChatDeclarationsLayout::Wire => config.encode(),
		ChatDeclarationsLayout::AndroidRoom => AndroidRoomConfig::from(config).encode(),
	}
}

/// The configuration that stored bytes hold, in either layout, or `None`
/// when they hold none.
///
/// Bytes that are not exactly one value of either layout, such as a
/// truncated row, read as `None`: the room has the default configuration
/// until the product declares it again.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn decode_chat_room_config(bytes: Vec<u8>) -> Option<ChatRoomConfig> {
	ChatRoomConfig::decode_all(&mut bytes.as_slice())
		.or_else(|_| AndroidRoomConfig::decode_all(&mut bytes.as_slice()).map(Into::into))
		.ok()
}

/// The bytes to store for the preview of a room.
///
/// In the [`ChatDeclarationsLayout::AndroidRoom`] layout an image badge keeps
/// the text form of its icon, as [`platform::chat_room_icon_text`] gives it, when that
/// text reads back as the same icon. Any other icon, such as an archive icon,
/// keeps the icon itself.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn encode_chat_room_preview(
	preview: ChatRoomPreview,
	layout: ChatDeclarationsLayout,
) -> Vec<u8> {
	match layout {
		ChatDeclarationsLayout::Wire => {
			let mut bytes = vec![WIRE_PREVIEW_VERSION];
			preview.encode_to(&mut bytes);
			bytes
		},
		ChatDeclarationsLayout::AndroidRoom => {
			let preview = AndroidRoomPreview::from(preview);
			if preview.holds_a_message() {
				let mut bytes = vec![WIRE_PREVIEW_VERSION];
				preview.encode_to(&mut bytes);
				bytes
			} else {
				preview.encode()
			}
		},
	}
}

/// The preview that stored bytes in `layout` hold, or `None` when they hold
/// none.
///
/// The [`ChatDeclarationsLayout::AndroidRoom`] layout also reads its first
/// form, which has no `pinned` and no `activity`: such a preview is not
/// pinned and has no activity. A preview without a version byte that holds a
/// message is `None`: its body is in the native form of the host, which the
/// host reads itself.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn decode_chat_room_preview(
	bytes: Vec<u8>,
	layout: ChatDeclarationsLayout,
) -> Option<ChatRoomPreview> {
	match layout {
		ChatDeclarationsLayout::Wire => match bytes.split_first() {
			Some((&WIRE_PREVIEW_VERSION, mut value)) => {
				ChatRoomPreview::decode_all(&mut value).ok()
			},
			_ => None,
		},
		ChatDeclarationsLayout::AndroidRoom => match bytes.split_first() {
			Some((&WIRE_PREVIEW_VERSION, mut value)) => AndroidRoomPreview::decode_all(&mut value)
				.ok()
				.filter(AndroidRoomPreview::holds_a_message)
				.map(Into::into),
			_ => AndroidRoomPreview::decode_all(&mut bytes.as_slice())
				.or_else(|_| {
					AndroidRoomFirstPreview::decode_all(&mut bytes.as_slice()).map(Into::into)
				})
				.ok()
				.filter(|preview| !preview.holds_a_message())
				.map(Into::into),
		},
	}
}

/// The first stored layout of a configuration on Android. The five fields
/// after `reaction_details` are written empty and not read.
#[derive(Encode, Decode)]
struct AndroidRoomConfig {
	product_source: bool,
	reaction_details: bool,
	participants: bool,
	message_actions: bool,
	allowed_reactions: Option<Vec<String>>,
	placeholder: Option<String>,
	report_seen: bool,
}

impl From<ChatRoomConfig> for AndroidRoomConfig {
	fn from(config: ChatRoomConfig) -> Self {
		Self {
			product_source: config.product_source,
			reaction_details: config.reaction_details,
			participants: false,
			message_actions: false,
			allowed_reactions: None,
			placeholder: None,
			report_seen: false,
		}
	}
}

impl From<AndroidRoomConfig> for ChatRoomConfig {
	fn from(config: AndroidRoomConfig) -> Self {
		Self { product_source: config.product_source, reaction_details: config.reaction_details }
	}
}

/// A preview on Android: the wire preview with its own badge.
#[derive(Encode, Decode)]
struct AndroidRoomPreview {
	timestamp: Option<u64>,
	badge: Option<AndroidRoomBadge>,
	last_message: Option<ChatPreviewMessage>,
	last_reaction: Option<ChatPreviewReaction>,
	unseen_reactions: u32,
	pinned: bool,
	activity: Option<ChatRoomActivity>,
}

/// The first layout of a preview on Android, before `pinned` and `activity`.
#[derive(Decode)]
struct AndroidRoomFirstPreview {
	timestamp: Option<u64>,
	badge: Option<AndroidRoomBadge>,
	last_message: Option<ChatPreviewMessage>,
	last_reaction: Option<ChatPreviewReaction>,
	unseen_reactions: u32,
}

/// A badge on Android. `Hidden` is never written; a stored one shows no
/// badge. `Image` keeps the text form of an icon, and `ImageSource` an icon
/// whose text form does not read back as the same icon.
#[derive(Encode, Decode)]
enum AndroidRoomBadge {
	Hidden,
	UnreadCount(u32),
	Image(String),
	ImageSource(ImageSource),
}

impl AndroidRoomPreview {
	fn holds_a_message(&self) -> bool {
		self.last_message.is_some() ||
			self.last_reaction.as_ref().is_some_and(|reaction| reaction.message.is_some())
	}
}

impl From<AndroidRoomFirstPreview> for AndroidRoomPreview {
	fn from(preview: AndroidRoomFirstPreview) -> Self {
		Self {
			timestamp: preview.timestamp,
			badge: preview.badge,
			last_message: preview.last_message,
			last_reaction: preview.last_reaction,
			unseen_reactions: preview.unseen_reactions,
			pinned: false,
			activity: None,
		}
	}
}

impl From<ChatRoomPreview> for AndroidRoomPreview {
	fn from(preview: ChatRoomPreview) -> Self {
		Self {
			timestamp: preview.timestamp,
			badge: preview.badge.map(|badge| match badge {
				ChatRoomBadge::UnreadCount { count } => AndroidRoomBadge::UnreadCount(count),
				ChatRoomBadge::Image { icon } => {
					let text = platform::chat_room_icon_text(Some(&icon));
					if image_source_from_text(&text).as_ref() == Some(&icon) {
						AndroidRoomBadge::Image(text)
					} else {
						AndroidRoomBadge::ImageSource(icon)
					}
				},
			}),
			last_message: preview.last_message,
			last_reaction: preview.last_reaction,
			unseen_reactions: preview.unseen_reactions,
			pinned: preview.pinned,
			activity: preview.activity,
		}
	}
}

impl From<AndroidRoomPreview> for ChatRoomPreview {
	fn from(preview: AndroidRoomPreview) -> Self {
		Self {
			timestamp: preview.timestamp,
			badge: preview.badge.and_then(|badge| match badge {
				AndroidRoomBadge::Hidden => Some(ChatRoomBadge::UnreadCount { count: 0 }),
				AndroidRoomBadge::UnreadCount(count) => Some(ChatRoomBadge::UnreadCount { count }),
				AndroidRoomBadge::Image(icon) => {
					image_source_from_text(&icon).map(|icon| ChatRoomBadge::Image { icon })
				},
				AndroidRoomBadge::ImageSource(icon) => Some(ChatRoomBadge::Image { icon }),
			}),
			last_message: preview.last_message,
			last_reaction: preview.last_reaction,
			unseen_reactions: preview.unseen_reactions,
			pinned: preview.pinned,
			activity: preview.activity,
		}
	}
}

/// The image that the text form of an icon names: a `data:` URL with a
/// Base64 payload is the inline image, any other text a Bulletin CID.
fn image_source_from_text(text: &str) -> Option<ImageSource> {
	use base64::{Engine, engine::general_purpose::STANDARD};

	if text.is_empty() {
		return None;
	}
	match text.strip_prefix("data:") {
		Some(url) => {
			let (_, payload) = url.split_once(";base64,")?;
			STANDARD.decode(payload).ok().map(ImageSource::Inline)
		},
		None => Some(ImageSource::Bulletin(text.to_owned())),
	}
}

#[cfg(test)]
mod tests;
