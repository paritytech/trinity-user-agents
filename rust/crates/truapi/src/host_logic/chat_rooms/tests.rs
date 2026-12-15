//! The shared acceptance cases of the product rooms a host stores, one test
//! for each case id. Each host runs the same cases against its adapter, so a
//! case keeps its id here.

use super::{
	ChatDeclarationsLayout, ChatFeedDecision, ChatFeedFacts, ChatFeedWrite, ChatHostRoomSupport,
	ChatListBadge, ChatListOrderKey, ChatListRow, ChatListRowFacts, ChatMessageAuthor,
	ChatMessageAuthor::{Product, User},
	ChatRoomConfigDecision, ChatRoomDeleteDecision, ChatStoredMessage, ChatStoredMessageIds,
	chat_feed_lookup, chat_list_order, chat_list_row, chat_stored_message_id,
	decide_chat_feed_update, decide_chat_room_config, decide_chat_room_delete,
	decode_chat_room_config, decode_chat_room_preview, encode_chat_room_config,
	encode_chat_room_preview,
	test_fixtures::{ANDROID_CONFIG, ANDROID_CONFIG_DEFAULT, ANDROID_PREVIEW, unhex},
};
use crate::latest::{
	ChatFeedUpdate, ChatMessage, ChatMessageBody, ChatMessageOrigin, ChatMessageStatus,
	ChatReactionSummary, ChatReply, ChatReplyPreview, ChatRoomBadge, ChatRoomConfig,
	ChatRoomPreview, HostChatUpdateFeedError, ImageSource,
};

const CHAT: &str = "room-a";

/// A room as one case finds it: the messages it holds, by product id and
/// author.
struct Room {
	persist: bool,
	exists: bool,
	messages: Vec<(&'static str, ChatMessageAuthor)>,
}

fn host_stored(messages: Vec<(&'static str, ChatMessageAuthor)>) -> Room {
	Room { persist: true, exists: true, messages }
}

/// Decide `update` in `room` as an adapter does: read the facts the lookup
/// names, then decide.
fn decide(room: &Room, update: ChatFeedUpdate) -> ChatFeedDecision {
	let lookup = chat_feed_lookup(CHAT, update);
	// The room holds every message under the id of a pushed message.
	let find = |ids: &ChatStoredMessageIds| {
		room.messages.iter().find_map(|&(id, author)| {
			let stored_id = chat_stored_message_id(CHAT, id);
			(stored_id == ids.pushed_id).then_some(ChatStoredMessage { stored_id, author })
		})
	};
	let facts = ChatFeedFacts {
		persist: room.persist,
		room_exists: room.exists,
		target: find(&lookup.target),
		reply_target_id: lookup.reply_to.as_ref().and_then(find).map(|reply| reply.stored_id),
	};
	decide_chat_feed_update(lookup, facts)
}

fn message(id: &str, author: &str) -> ChatMessage {
	ChatMessage {
		message_id: id.into(),
		origin: ChatMessageOrigin { participant_id: author.into() },
		timestamp: 1,
		body: ChatMessageBody::Text { text: "hi".into() },
		status: ChatMessageStatus::Sent,
		reply: None,
		edited_at: None,
		reactions: Vec::new(),
		request: false,
	}
}

fn stored(id: &str) -> String {
	chat_stored_message_id(CHAT, id)
}

fn applied(write: ChatFeedWrite) -> ChatFeedDecision {
	ChatFeedDecision::Apply { write }
}

fn refused(error: HostChatUpdateFeedError) -> ChatFeedDecision {
	ChatFeedDecision::Refuse { error }
}

fn placed(message_id: &str, participant_id: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::ReactionPlaced {
		message_id: message_id.to_owned(),
		participant_id: participant_id.to_owned(),
		emoji: "👍".to_owned(),
	}
}

fn removed(message_id: &str, participant_id: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::ReactionRemoved {
		message_id: message_id.to_owned(),
		participant_id: participant_id.to_owned(),
		emoji: "👍".to_owned(),
	}
}

#[test]
fn feed_new_001_a_new_message_is_stored() {
	assert_eq!(
		decide(&host_stored(vec![]), ChatFeedUpdate::New(message("m1", "product"))),
		applied(ChatFeedWrite::Insert { stored_id: stored("m1"), reply_to: None })
	);
}

#[test]
fn feed_new_002_an_id_the_room_holds_is_a_duplicate() {
	assert_eq!(
		decide(&host_stored(vec![("m1", Product)]), ChatFeedUpdate::New(message("m1", "product"))),
		refused(HostChatUpdateFeedError::DuplicateMessage)
	);
}

#[test]
fn feed_new_003_the_same_id_in_another_room_is_another_message() {
	let other_room = chat_feed_lookup("room-b", ChatFeedUpdate::New(message("m1", "product")));
	let this_room = chat_feed_lookup(CHAT, ChatFeedUpdate::New(message("m1", "product")));

	assert_ne!(other_room.target.pushed_id, this_room.target.pushed_id);
}

#[test]
fn feed_new_004_a_message_of_the_contact_is_written_by_the_product() {
	assert_eq!(
		decide(&host_stored(vec![]), ChatFeedUpdate::New(message("m2", "contact"))),
		applied(ChatFeedWrite::Insert { stored_id: stored("m2"), reply_to: None })
	);
}

#[test]
fn feed_own_001_to_004_a_product_cannot_write_or_react_as_the_user() {
	let mut quoting = message("m4", "product");
	quoting.reply = Some(ChatReply {
		message_id: "u1".into(),
		preview: Some(ChatReplyPreview {
			origin: ChatMessageOrigin { participant_id: "user".into() },
			body: ChatMessageBody::Text { text: "q".into() },
		}),
	});
	let mut counted = message("m5", "product");
	counted.reactions = vec![ChatReactionSummary {
		emoji: "👍".into(),
		count: 1,
		reacted_by_user: true,
		unseen: false,
	}];
	let room = host_stored(vec![("m1", Product), ("u1", User)]);

	for update in [
		ChatFeedUpdate::New(message("m3", "user")),
		ChatFeedUpdate::New(quoting),
		ChatFeedUpdate::New(counted),
		placed("m1", "user"),
	] {
		assert_eq!(decide(&room, update), refused(HostChatUpdateFeedError::NotOwner));
	}
}

#[test]
fn feed_own_005_a_room_the_product_stores_shows_a_message_of_the_user() {
	let room = Room { persist: false, exists: true, messages: vec![] };

	assert_eq!(
		decide(&room, ChatFeedUpdate::New(message("u9", "user"))),
		applied(ChatFeedWrite::ShowOnly)
	);
}

#[test]
fn feed_room_003_a_room_gone_before_the_write_is_an_unknown_room() {
	let room = Room { persist: true, exists: false, messages: vec![("m1", Product)] };

	assert_eq!(
		decide(&room, ChatFeedUpdate::Deleted { message_id: "m1".into() }),
		refused(HostChatUpdateFeedError::UnknownRoom)
	);
}

#[test]
fn feed_edit_001_to_004_an_edit_changes_only_a_message_of_the_product() {
	let edit = |id: &str, at| ChatFeedUpdate::Edited {
		message_id: id.into(),
		body: ChatMessageBody::Text { text: "b".into() },
		edited_at: at,
	};
	let room = host_stored(vec![("m1", Product), ("u1", User)]);

	assert_eq!(
		decide(&room, edit("m1", 1_700_000_000_000)),
		applied(ChatFeedWrite::Edit { stored_id: stored("m1"), edited_at: 1_700_000_000_000 })
	);
	assert_eq!(decide(&room, edit("u1", 1)), refused(HostChatUpdateFeedError::NotOwner));
	assert_eq!(decide(&room, edit("nope", 1)), refused(HostChatUpdateFeedError::UnknownMessage));
	// A second edit is the same write: the host keeps one revision.
	assert_eq!(
		decide(&room, edit("m1", 2)),
		applied(ChatFeedWrite::Edit { stored_id: stored("m1"), edited_at: 2 })
	);
}

#[test]
fn feed_repl_001_002_a_replacement_redraws_a_message_of_the_product() {
	let room = host_stored(vec![("c1", Product), ("u1", User)]);

	assert_eq!(
		decide(&room, ChatFeedUpdate::Replaced(message("c1", "product"))),
		applied(ChatFeedWrite::Replace { stored_id: stored("c1"), reply_to: None })
	);
	assert_eq!(
		decide(&room, ChatFeedUpdate::Replaced(message("u1", "product"))),
		refused(HostChatUpdateFeedError::NotOwner)
	);
}

#[test]
fn feed_del_001_to_003_a_delete_removes_only_a_message_of_the_product() {
	let room = host_stored(vec![("m1", Product), ("u1", User)]);
	let delete = |id: &str| ChatFeedUpdate::Deleted { message_id: id.into() };

	assert_eq!(
		decide(&room, delete("m1")),
		applied(ChatFeedWrite::Delete { stored_id: stored("m1") })
	);
	assert_eq!(decide(&room, delete("u1")), refused(HostChatUpdateFeedError::NotOwner));
	// A repeated delete finds no message, as a first delete of an unknown one.
	assert_eq!(
		decide(&host_stored(vec![]), delete("m1")),
		refused(HostChatUpdateFeedError::UnknownMessage)
	);
}

#[test]
fn feed_order_001_an_unknown_message_comes_before_ownership() {
	assert_eq!(
		decide(&host_stored(vec![]), ChatFeedUpdate::Replaced(message("gone", "product"))),
		refused(HostChatUpdateFeedError::UnknownMessage)
	);
}

#[test]
fn feed_react_001_to_005_a_reaction_keeps_its_participant() {
	let room = host_stored(vec![("m1", Product), ("u1", User)]);

	assert_eq!(
		decide(&room, placed("nope", "contact")),
		refused(HostChatUpdateFeedError::UnknownMessage)
	);
	for target in ["m1", "u1"] {
		assert_eq!(
			decide(&room, placed(target, "contact")),
			applied(ChatFeedWrite::PlaceReaction {
				stored_id: stored(target),
				participant_id: "contact".into(),
				emoji: "👍".into(),
			})
		);
	}
	// Removing a reaction the host does not hold is applied; the write
	// removes nothing.
	assert_eq!(
		decide(&room, removed("m1", "product")),
		applied(ChatFeedWrite::RemoveReaction {
			stored_id: stored("m1"),
			participant_id: "product".into(),
			emoji: "👍".into(),
		})
	);
}

#[test]
fn feed_status_001_to_003_a_status_changes_only_a_message_of_the_user() {
	let room = host_stored(vec![("m1", Product), ("u1", User)]);
	let status = |id: &str, status| ChatFeedUpdate::StatusChanged { message_id: id.into(), status };

	assert_eq!(
		decide(&room, status("nope", ChatMessageStatus::Read)),
		refused(HostChatUpdateFeedError::UnknownMessage)
	);
	assert_eq!(
		decide(&room, status("m1", ChatMessageStatus::Read)),
		applied(ChatFeedWrite::Nothing)
	);
	// No order between statuses: a host takes the status it is given.
	assert_eq!(
		decide(&room, status("u1", ChatMessageStatus::Sent)),
		applied(ChatFeedWrite::SetStatus {
			stored_id: stored("u1"),
			status: ChatMessageStatus::Sent
		})
	);
}

#[test]
fn feed_persist_001_a_room_the_product_stores_writes_nothing() {
	let room = Room { persist: false, exists: true, messages: vec![] };

	assert_eq!(
		decide(&room, ChatFeedUpdate::New(message("p1", "product"))),
		applied(ChatFeedWrite::ShowOnly)
	);
}

fn config(product_source: bool, reaction_details: bool) -> ChatRoomConfig {
	ChatRoomConfig { product_source, reaction_details }
}

const ALL: ChatHostRoomSupport =
	ChatHostRoomSupport { product_source: true, reaction_details: true };

#[test]
fn room_cfg_001_to_003_only_a_change_of_product_source_discards() {
	let stored = Some(encode_chat_room_config(config(false, false), ChatDeclarationsLayout::Wire));
	let decide = |requested| {
		decide_chat_room_config(stored.clone(), requested, ALL, ChatDeclarationsLayout::Wire)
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
		decide_chat_room_config(
			None,
			config(true, false),
			phone,
			ChatDeclarationsLayout::AndroidRoom
		),
		ChatRoomConfigDecision::Unsupported
	);
}

#[test]
fn room_del_001_to_003_a_delete_changes_only_a_room_of_the_product() {
	assert_eq!(decide_chat_room_delete(false), ChatRoomDeleteDecision::NothingToDelete);
	assert_eq!(decide_chat_room_delete(true), ChatRoomDeleteDecision::Delete);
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
		host_unread_count: 4,
		host_unseen_reaction: false,
	})
}

#[test]
fn list_badge_001_to_003_a_declared_badge_replaces_the_host_count() {
	let shown = |badge| {
		let row = row(badge);
		(row.badge, row.declared_unread)
	};
	let icon = ImageSource::Archive("badge.png".into());

	assert_eq!(shown(None), (ChatListBadge::Count { count: 4 }, None));
	assert_eq!(
		shown(Some(ChatRoomBadge::UnreadCount { count: 7 })),
		(ChatListBadge::Count { count: 7 }, Some(7))
	);
	assert_eq!(
		shown(Some(ChatRoomBadge::UnreadCount { count: 0 })),
		(ChatListBadge::None, Some(0))
	);
	assert_eq!(
		shown(Some(ChatRoomBadge::Image { icon: icon.clone() })),
		(ChatListBadge::Image { icon }, Some(0))
	);
}
