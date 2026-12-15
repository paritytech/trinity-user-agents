//! The shared acceptance cases of the product rooms a host stores, one test
//! for each case id. Each host runs the same cases against its adapter, so a
//! case keeps its id here. The feed cases are with the decision the core runs,
//! in `runtime/chat_feed_storage/decision/tests/acceptance.rs`.

use super::{
	ChatDeclarationsLayout, ChatHostRoomSupport, ChatListOrderKey, ChatListRow, ChatListRowFacts,
	ChatRoomConfigDecision, chat_list_order, chat_list_row, chat_room_config_decision,
	declarations::encode_chat_room_config, decode_chat_room_config, decode_chat_room_preview,
	encode_chat_room_preview,
	test_fixtures::{ANDROID_CONFIG, ANDROID_CONFIG_DEFAULT, ANDROID_PREVIEW, unhex},
};
use crate::latest::{ChatRoomBadge, ChatRoomConfig, ChatRoomPreview, ImageSource};

fn config(product_source: bool, reaction_details: bool) -> ChatRoomConfig {
	ChatRoomConfig { product_source, reaction_details }
}

const ALL: ChatHostRoomSupport =
	ChatHostRoomSupport { product_source: true, reaction_details: true };

#[test]
fn room_cfg_001_to_003_only_a_change_of_product_source_discards() {
	let stored = Some(encode_chat_room_config(config(false, false), ChatDeclarationsLayout::Wire));
	let decide = |requested| {
		chat_room_config_decision(stored.clone(), requested, ALL, ChatDeclarationsLayout::Wire)
	};

	assert_eq!(
		decide(config(true, false)),
		ChatRoomConfigDecision::Store { config: vec![1, 0], discard_history: true }
	);
	assert_eq!(decide(config(false, false)), ChatRoomConfigDecision::Unchanged);
	assert_eq!(
		decide(config(false, true)),
		ChatRoomConfigDecision::Store { config: vec![0, 1], discard_history: false }
	);
}

#[test]
fn room_cfg_unsupported_a_phone_refuses_product_source_before_any_change() {
	let phone = ChatHostRoomSupport { product_source: false, reaction_details: true };

	assert_eq!(
		chat_room_config_decision(
			None,
			config(true, false),
			phone,
			ChatDeclarationsLayout::AndroidRoom
		),
		ChatRoomConfigDecision::Unsupported
	);
}

#[test]
fn room_bytes_001_frozen_android_bytes_decode() {
	assert_eq!(decode_chat_room_config(unhex(ANDROID_CONFIG)), Some(config(true, false)));
	assert_eq!(decode_chat_room_config(unhex(ANDROID_CONFIG_DEFAULT)), Some(config(false, false)));
	assert_eq!(
		decode_chat_room_preview(unhex(ANDROID_PREVIEW), ChatDeclarationsLayout::AndroidRoom)
			.map(|preview| (preview.timestamp, preview.badge, preview.unseen_reactions)),
		Some((Some(1_700_000_000_000), Some(ChatRoomBadge::UnreadCount { count: 3 }), 2))
	);
}

fn order_key(
	id: &str,
	pinned: bool,
	product_time: Option<u64>,
	message: Option<(i64, u64)>,
) -> ChatListOrderKey {
	ChatListOrderKey {
		pinned,
		product_time,
		message_order: message.map(|(order, _)| order),
		message_time: message.map(|(_, time)| time),
		tie_break: id.into(),
	}
}

fn order(keys: Vec<ChatListOrderKey>) -> Vec<String> {
	let ids: Vec<String> = keys.iter().map(|key| key.tie_break.clone()).collect();
	chat_list_order(keys)
		.into_iter()
		.map(|index| ids[usize::try_from(index).expect("an index fits")].clone())
		.collect()
}

#[test]
fn list_order_001_pinned_rooms_come_first_by_time() {
	assert_eq!(
		order(vec![
			order_key("a", false, Some(300), None),
			order_key("b", true, Some(100), None),
			order_key("c", true, Some(200), None),
		]),
		["c", "b", "a"]
	);
}

#[test]
fn list_order_002_a_room_without_a_declared_time_sorts_by_its_newest_message() {
	assert_eq!(
		order(vec![
			order_key("a", false, None, Some((1, 500))),
			order_key("b", false, Some(400), None)
		]),
		["a", "b"]
	);
}

fn row(badge: Option<ChatRoomBadge>) -> ChatListRow {
	let preview = ChatRoomPreview {
		timestamp: None,
		badge,
		last_message: None,
		last_reaction: None,
		unseen_reactions: 0,
		pinned: false,
		activity: None,
	};
	chat_list_row(ChatListRowFacts {
		stored_config: None,
		stored_preview: Some(encode_chat_room_preview(preview, ChatDeclarationsLayout::Wire)),
		layout: ChatDeclarationsLayout::Wire,
		host_unseen_reaction: false,
	})
}

// The row carries the declared badge as it is, so a host tells a declared
// count from its own: `None` keeps the host count, a count of zero hides the
// badge, and an image replaces the count and adds nothing to the unread total.
#[test]
fn list_badge_001_to_003_a_declared_badge_replaces_the_host_count() {
	let icon = ImageSource::Archive("badge.png".into());

	for badge in [
		None,
		Some(ChatRoomBadge::UnreadCount { count: 7 }),
		Some(ChatRoomBadge::UnreadCount { count: 0 }),
		Some(ChatRoomBadge::Image { icon }),
	] {
		assert_eq!(row(badge.clone()).badge, badge);
	}
}
