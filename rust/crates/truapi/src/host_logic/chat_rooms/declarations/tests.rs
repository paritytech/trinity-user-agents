use super::{
	decode_chat_room_config, decode_chat_room_preview, encode_chat_room_config,
	encode_chat_room_preview,
};
use crate::latest::{
	ChatMessageBody, ChatMessageOrigin, ChatMessageStatus, ChatPreviewMessage, ChatPreviewReaction,
	ChatRoomActivity, ChatRoomBadge, ChatRoomConfig, ChatRoomPreview, ImageSource,
};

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

fn full_preview() -> ChatRoomPreview {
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
	ChatRoomPreview {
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
	}
}

#[test]
fn a_config_is_stored_as_its_scale_value() {
	assert_eq!(hex::encode(encode_chat_room_config(config(true, false))), "0100");
	assert_eq!(decode_chat_room_config(vec![0, 1]), Some(config(false, true)));
}

#[test]
fn config_bytes_that_are_not_one_config_are_not_declared() {
	for bytes in [vec![], vec![9], vec![1, 9], vec![0, 0, 0]] {
		assert_eq!(decode_chat_room_config(bytes.clone()), None, "{bytes:?}");
	}
}

#[test]
fn a_preview_is_its_version_byte_then_its_scale_value() {
	assert_eq!(hex::encode(encode_chat_room_preview(empty_preview())), "0300000000000000000000");
}

#[test]
fn a_preview_round_trips() {
	for preview in [empty_preview(), full_preview()] {
		assert_eq!(
			decode_chat_room_preview(encode_chat_room_preview(preview.clone())),
			Some(preview)
		);
	}
}

#[test]
fn every_badge_icon_round_trips() {
	let icons = [
		ImageSource::Archive("icons/badge.png".into()),
		ImageSource::Bulletin("bafkreicid".into()),
		ImageSource::Inline(b"\x89PNG\r\n\x1a\nrest".to_vec()),
	];

	for icon in icons {
		let preview =
			ChatRoomPreview { badge: Some(ChatRoomBadge::Image { icon }), ..empty_preview() };
		assert_eq!(
			decode_chat_room_preview(encode_chat_room_preview(preview.clone())),
			Some(preview)
		);
	}
}

#[test]
fn preview_bytes_that_are_not_one_versioned_preview_are_not_declared() {
	let bytes = encode_chat_room_preview(full_preview());
	let mut other_version = bytes.clone();
	other_version[0] = 2;
	let mut trailing = bytes.clone();
	trailing.push(0);

	for bytes in [vec![], vec![3], bytes[1..].to_vec(), other_version, trailing] {
		assert_eq!(decode_chat_room_preview(bytes.clone()), None, "{bytes:?}");
	}
}
