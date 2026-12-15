//! The shared acceptance cases of feed updates, one test for each case id.
//! Each host runs the same cases against its adapter, so a case keeps its id
//! here. The room and chat list cases are in `host_logic/chat_rooms/tests.rs`.

use truapi::latest::{
	ChatFeedUpdate, ChatMessage, ChatMessageBody, ChatMessageOrigin, ChatMessageStatus,
	ChatReactionSummary, ChatReply, ChatReplyPreview, HostChatUpdateFeedError,
};

use super::super::{ChatFeedDecision, chat_feed_decision, prepare_chat_feed_update};
use crate::host_logic::chat_rooms::{
	ChatFeedMatches, ChatFeedRoomSnapshot, ChatFeedWrite, ChatMessageAuthor,
	ChatMessageAuthor::{Product, User},
	ChatStoredMessage, chat_stored_message_id,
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

/// Decide `update` in `room` as the core does: from the snapshot a store
/// reads for it.
fn decide(room: &Room, update: ChatFeedUpdate) -> ChatFeedDecision {
	let prepared = prepare_chat_feed_update(update);
	let read = prepared.read();
	// The room holds every message under the id of a pushed message.
	let matches = |id: &str| ChatFeedMatches {
		pushed: room
			.messages
			.iter()
			.find(|(held, _)| *held == id)
			.map(|&(_, author)| ChatStoredMessage { stored_id: stored(id), author }),
		bare: None,
	};
	let snapshot = room.exists.then(|| ChatFeedRoomSnapshot {
		chat_key: CHAT.into(),
		persist: room.persist,
		target: matches(&read.message_id),
		reply_to: read.reply_to.as_deref().map(matches).unwrap_or_default(),
	});
	chat_feed_decision(&prepared, snapshot.as_ref()).expect("the snapshot answers its read")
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
	assert_ne!(chat_stored_message_id("room-b", "m1"), chat_stored_message_id(CHAT, "m1"));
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
