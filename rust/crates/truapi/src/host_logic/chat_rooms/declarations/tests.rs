use super::*;
use crate::latest::{ChatMessageBody, ChatMessageOrigin, ChatMessageStatus};

fn hex(bytes: &[u8]) -> String {
	bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
	(0..text.len())
		.step_by(2)
		.map(|index| u8::from_str_radix(&text[index..index + 2], 16).expect("fixture is hex"))
		.collect()
}

fn config(product_source: bool, reaction_details: bool) -> ChatRoomConfig {
	ChatRoomConfig { product_source, reaction_details }
}

fn empty_preview() -> ChatRoomPreview {
	ChatRoomPreview {
		timestamp: None,
		badge: None,
		last_message: None,
		last_reaction: None,
		unseen_reactions: 0,
		pinned: false,
		activity: None,
	}
}

// Frozen bytes that the Android host stores
// (`ChatRoomDeclarationsScaleConformanceTest.kt`). Never change them.
const ANDROID_CONFIG: &str = "01000100010810f09f918d10f09f94a5011841736b206d6501";
const ANDROID_CONFIG_DEFAULT: &str = "00000000000000";
const ANDROID_PREVIEW: &str = "010068e5cf8b010000010103000000000110f09f918d00000002000000";
const ANDROID_PREVIEW_HIDDEN: &str = "000100000000000000";
const ANDROID_PREVIEW_PINNED: &str = "0001028468747470733a2f2f6578616d706c652e696e76616c69642f62616467652e706e6700000000000001013442656e20697320747970696e6701";

#[test]
fn the_wire_config_is_the_scale_value_of_the_wire_type() {
	assert_eq!(
		hex(&encode_chat_room_config(config(true, false), ChatDeclarationsLayout::Wire)),
		"0100"
	);
	assert_eq!(decode_chat_room_config(unhex("0001")), Some(config(false, true)));
}

#[test]
fn the_android_config_keeps_its_first_layout() {
	assert_eq!(
		hex(&encode_chat_room_config(
			ChatRoomConfig::default(),
			ChatDeclarationsLayout::AndroidRoom
		)),
		ANDROID_CONFIG_DEFAULT
	);
	assert_eq!(decode_chat_room_config(unhex(ANDROID_CONFIG)), Some(config(true, false)));
	assert_eq!(decode_chat_room_config(unhex(ANDROID_CONFIG_DEFAULT)), Some(config(false, false)));
}

#[test]
fn config_bytes_that_do_not_decode_are_not_declared() {
	for bytes in [vec![], vec![9], vec![1, 9], vec![0, 0, 0]] {
		assert_eq!(decode_chat_room_config(bytes.clone()), None, "{bytes:?}");
	}
}

#[test]
fn an_android_preview_in_its_first_layout_reads_unpinned_without_activity() {
	let expected = ChatRoomPreview {
		timestamp: Some(1_700_000_000_000),
		badge: Some(ChatRoomBadge::UnreadCount { count: 3 }),
		last_reaction: Some(ChatPreviewReaction {
			emoji: "👍".into(),
			by_user: false,
			message: None,
			removed: false,
		}),
		unseen_reactions: 2,
		..empty_preview()
	};

	assert_eq!(
		decode_chat_room_preview(unhex(ANDROID_PREVIEW), ChatDeclarationsLayout::AndroidRoom),
		Some(expected)
	);
	assert_eq!(
		decode_chat_room_preview(
			unhex(ANDROID_PREVIEW_HIDDEN),
			ChatDeclarationsLayout::AndroidRoom
		)
		.and_then(|preview| preview.badge),
		Some(ChatRoomBadge::UnreadCount { count: 0 })
	);
}

#[test]
fn a_pinned_android_preview_with_an_image_badge_and_an_activity_keeps_its_frozen_bytes() {
	let preview = ChatRoomPreview {
		badge: Some(ChatRoomBadge::Image {
			icon: ImageSource::Bulletin("https://example.invalid/badge.png".into()),
		}),
		pinned: true,
		activity: Some(ChatRoomActivity { text: "Ben is typing".into(), ongoing: true }),
		..empty_preview()
	};

	assert_eq!(
		hex(&encode_chat_room_preview(preview.clone(), ChatDeclarationsLayout::AndroidRoom)),
		ANDROID_PREVIEW_PINNED
	);
	assert_eq!(
		decode_chat_room_preview(
			unhex(ANDROID_PREVIEW_PINNED),
			ChatDeclarationsLayout::AndroidRoom
		),
		Some(preview)
	);
}

#[test]
fn a_preview_round_trips_in_each_layout() {
	let message = ChatPreviewMessage {
		message_id: "m1".into(),
		origin: ChatMessageOrigin { participant_id: "product".into() },
		timestamp: 5,
		body: ChatMessageBody::Text { text: "hi".into() },
		status: ChatMessageStatus::Read,
		reply_to: None,
		edited_at: Some(6),
		request: true,
	};
	let preview = ChatRoomPreview {
		timestamp: Some(9),
		badge: Some(ChatRoomBadge::UnreadCount { count: 1 }),
		last_message: Some(message.clone()),
		last_reaction: Some(ChatPreviewReaction {
			emoji: "🔥".into(),
			by_user: true,
			message: Some(message),
			removed: true,
		}),
		unseen_reactions: 0,
		pinned: true,
		activity: Some(ChatRoomActivity { text: "Ben is typing".into(), ongoing: false }),
	};

	for layout in [ChatDeclarationsLayout::Wire, ChatDeclarationsLayout::AndroidRoom] {
		let bytes = encode_chat_room_preview(preview.clone(), layout);
		assert_eq!(decode_chat_room_preview(bytes, layout), Some(preview.clone()), "{layout:?}");
	}
}

#[test]
fn an_inline_badge_image_keeps_its_bytes_in_the_android_layout() {
	let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
	let preview = ChatRoomPreview {
		badge: Some(ChatRoomBadge::Image { icon: ImageSource::Inline(png) }),
		..empty_preview()
	};
	let bytes = encode_chat_room_preview(preview.clone(), ChatDeclarationsLayout::AndroidRoom);

	assert_eq!(decode_chat_room_preview(bytes, ChatDeclarationsLayout::AndroidRoom), Some(preview));
}

#[test]
fn a_wire_preview_needs_its_version_byte() {
	let mut bytes = encode_chat_room_preview(empty_preview(), ChatDeclarationsLayout::Wire);
	assert_eq!(bytes[0], 3);

	bytes[0] = 2;
	assert_eq!(decode_chat_room_preview(bytes, ChatDeclarationsLayout::Wire), None);
	assert_eq!(decode_chat_room_preview(Vec::new(), ChatDeclarationsLayout::Wire), None);
}

#[test]
fn every_badge_icon_reads_back_as_itself_in_the_android_layout() {
	let icons = [
		ImageSource::Archive("icons/badge.png".into()),
		ImageSource::Bulletin("bafkreicid".into()),
		ImageSource::Inline(b"\x89PNG\r\n\x1a\nrest".to_vec()),
		ImageSource::Inline(b"not an image".to_vec()),
	];

	for icon in icons {
		let preview =
			ChatRoomPreview { badge: Some(ChatRoomBadge::Image { icon }), ..empty_preview() };
		let bytes = encode_chat_room_preview(preview.clone(), ChatDeclarationsLayout::AndroidRoom);
		assert_eq!(
			decode_chat_room_preview(bytes, ChatDeclarationsLayout::AndroidRoom),
			Some(preview)
		);
	}
}

fn preview_with_a_message() -> ChatRoomPreview {
	ChatRoomPreview {
		last_message: Some(ChatPreviewMessage {
			message_id: "m1".into(),
			origin: ChatMessageOrigin { participant_id: "product".into() },
			timestamp: 5,
			body: ChatMessageBody::Text { text: "hi".into() },
			status: ChatMessageStatus::Sent,
			reply_to: None,
			edited_at: None,
			request: false,
		}),
		..empty_preview()
	}
}

// The first Android builds stored the body of a preview message in the native
// form of the host. A preview with a message now starts with a version byte,
// which no stored preview of those builds starts with, so the host can tell
// the two apart and read the old one itself.
#[test]
fn an_android_preview_with_a_message_starts_with_a_version_byte() {
	let bytes =
		encode_chat_room_preview(preview_with_a_message(), ChatDeclarationsLayout::AndroidRoom);

	assert_eq!(bytes[0], 3);
	assert_eq!(
		decode_chat_room_preview(bytes[1..].to_vec(), ChatDeclarationsLayout::AndroidRoom),
		None
	);
	assert_eq!(
		hex(&encode_chat_room_preview(empty_preview(), ChatDeclarationsLayout::AndroidRoom))[..2],
		*"00"
	);
}

#[test]
fn a_versioned_android_preview_without_a_message_is_not_a_preview() {
	let mut bytes = vec![3];
	bytes.extend(encode_chat_room_preview(empty_preview(), ChatDeclarationsLayout::AndroidRoom));

	assert_eq!(decode_chat_room_preview(bytes, ChatDeclarationsLayout::AndroidRoom), None);
}
