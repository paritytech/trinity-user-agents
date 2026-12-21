use super::{
	ChatListLine, ChatListOrderKey, ChatListRow, ChatListRowFacts, chat_list_order, chat_list_row,
};
use crate::{
	host_logic::chat_rooms::{
		declarations::encode_chat_room_config, encode_chat_room_preview,
	},
	latest::{
		ChatMessageBody, ChatMessageOrigin, ChatMessageStatus, ChatPreviewMessage,
		ChatPreviewReaction, ChatRoomActivity, ChatRoomConfig, ChatRoomPreview,
	},
};

fn preview() -> ChatRoomPreview {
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

fn message(timestamp: u64) -> ChatPreviewMessage {
	ChatPreviewMessage {
		message_id: "m1".into(),
		origin: ChatMessageOrigin { participant_id: "product".into() },
		timestamp,
		body: ChatMessageBody::Text { text: "hi".into() },
		status: ChatMessageStatus::Sent,
		reply_to: None,
		edited_at: None,
		request: false,
	}
}

fn facts(product_source: bool, preview: Option<ChatRoomPreview>) -> ChatListRowFacts {
	ChatListRowFacts {
		stored_config: Some(encode_chat_room_config(ChatRoomConfig { product_source, reaction_details: false })),
		stored_preview: preview.map(encode_chat_room_preview),
		host_unseen_reaction: true,
	}
}

#[test]
fn a_room_without_a_preview_shows_what_the_host_holds() {
	assert_eq!(
		chat_list_row(facts(false, None)),
		ChatListRow {
			pinned: false,
			product_time: None,
			badge: None,
			line: ChatListLine::HostLastMessage,
			unseen_reaction: true,
		}
	);
}

#[test]
fn the_line_prefers_an_activity_then_a_reaction_then_the_declared_message() {
	let activity = ChatRoomActivity { text: "Ben is typing".into(), ongoing: true };
	let reaction =
		ChatPreviewReaction { emoji: "👍".into(), by_user: false, message: None, removed: false };
	let full = ChatRoomPreview {
		last_message: Some(message(5)),
		last_reaction: Some(reaction.clone()),
		activity: Some(activity.clone()),
		..preview()
	};
	let line = |preview| chat_list_row(facts(false, Some(preview))).line;

	assert_eq!(line(full.clone()), ChatListLine::Activity(activity));
	assert_eq!(
		line(ChatRoomPreview { activity: None, ..full.clone() }),
		ChatListLine::Reaction(reaction)
	);
	assert_eq!(
		line(ChatRoomPreview { activity: None, last_reaction: None, ..full }),
		ChatListLine::Message(message(5))
	);
	assert_eq!(line(preview()), ChatListLine::HostLastMessage);
}

#[test]
fn a_room_the_product_stores_sorts_by_its_declared_message_without_a_timestamp() {
	let with_message = ChatRoomPreview { last_message: Some(message(5)), ..preview() };

	assert_eq!(chat_list_row(facts(true, Some(with_message.clone()))).product_time, Some(5));
	assert_eq!(chat_list_row(facts(false, Some(with_message.clone()))).product_time, None);
	assert_eq!(
		chat_list_row(facts(false, Some(ChatRoomPreview { timestamp: Some(9), ..with_message })))
			.product_time,
		Some(9)
	);
}

#[test]
fn a_room_the_product_stores_takes_its_unseen_reaction_from_the_preview_only() {
	assert!(
		!chat_list_row(facts(true, Some(preview()))).unseen_reaction,
		"the host holds no reactions of a room whose product keeps the messages"
	);
	assert!(
		chat_list_row(facts(false, Some(preview()))).unseen_reaction,
		"a room the host stores keeps the reaction the host holds"
	);
	assert!(
		chat_list_row(facts(true, Some(ChatRoomPreview { unseen_reactions: 1, ..preview() })))
			.unseen_reaction,
		"the product counts the unseen reactions of a room it keeps"
	);
}

fn key(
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
		.map(|index| ids[index as usize].clone())
		.collect()
}

#[test]
fn pinned_rooms_come_first_and_keep_their_time_order() {
	assert_eq!(
		order(vec![
			key("a", false, Some(300), None),
			key("b", true, Some(100), None),
			key("c", true, Some(200), None),
		]),
		["c", "b", "a"]
	);
}

#[test]
fn a_product_time_goes_between_chats_by_the_time_of_their_newest_message() {
	assert_eq!(
		order(vec![
			key("old-chat", false, None, Some((1, 100))),
			key("room", false, Some(400), None),
			key("new-chat", false, None, Some((2, 500))),
			key("empty-chat", false, None, None),
		]),
		["new-chat", "room", "old-chat", "empty-chat"]
	);
}

#[test]
fn chats_keep_the_local_order_of_their_messages() {
	// A message received late has an older time but a newer local order.
	assert_eq!(
		order(vec![key("a", false, None, Some((1, 900))), key("b", false, None, Some((2, 100)))]),
		["b", "a"]
	);
}

#[test]
fn equal_rows_go_by_their_tie_break() {
	assert_eq!(
		order(vec![
			key("b", false, Some(5), None),
			key("a", false, Some(5), None),
			key("d", false, None, Some((1, 1))),
			key("c", false, None, Some((1, 1))),
		]),
		["a", "b", "c", "d"]
	);
}

#[test]
fn a_skewed_triple_has_one_order_for_every_permutation() {
	let a = key("a", false, None, Some((10, 100)));
	let b = key("b", false, None, Some((5, 300)));
	let c = key("c", false, Some(200), None);
	let expected = ["c", "a", "b"];

	for keys in [
		vec![a.clone(), b.clone(), c.clone()],
		vec![a.clone(), c.clone(), b.clone()],
		vec![b.clone(), a.clone(), c.clone()],
		vec![b.clone(), c.clone(), a.clone()],
		vec![c.clone(), a.clone(), b.clone()],
		vec![c.clone(), b.clone(), a.clone()],
	] {
		assert_eq!(order(keys), expected);
	}
}

#[test]
fn equal_product_rows_go_by_tie_break_for_every_permutation() {
	let product_b = key("b", false, Some(200), None);
	let product_a = key("a", false, Some(200), None);
	let product_c = key("c", false, Some(200), None);
	let native = key("", false, None, Some((10, 100)));

	for keys in [
		vec![product_b.clone(), product_a.clone(), product_c.clone(), native.clone()],
		vec![native.clone(), product_c.clone(), product_b.clone(), product_a.clone()],
		vec![product_a.clone(), native.clone(), product_b.clone(), product_c.clone()],
	] {
		assert_eq!(order(keys), ["a", "b", "c", ""]);
	}
}

#[test]
fn equal_native_rows_keep_the_host_order() {
	let first = key("", false, None, Some((10, 100)));
	let second = key("", false, None, Some((10, 100)));

	// Equal native rows stay in the order the host gave them: the sorted
	// order returns the same indices in input order.
	assert_eq!(chat_list_order(vec![first.clone(), second.clone()]), [0, 1]);
	assert_eq!(chat_list_order(vec![second, first]), [0, 1]);
}
