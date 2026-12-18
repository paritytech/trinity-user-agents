use truapi::latest::{
	ChatFeedUpdate, ChatMessage, ChatMessageBody, ChatMessageOrigin, ChatMessageStatus,
	ChatReactionSummary, ChatReply, ChatReplyPreview, HostChatUpdateFeedError,
};

use super::{ChatFeedDecision, ChatFeedSnapshotMismatch, chat_feed_decision, prepare_chat_feed_update};
use crate::host_logic::chat_rooms::{
	ChatFeedMatches, ChatFeedRead, ChatFeedRoomSnapshot, ChatFeedWrite, ChatMessageAuthor,
	ChatStoredMessage,
};

mod acceptance;

const CHAT: &str = "chat-a";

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

fn replying(id: &str, reply_to: &str) -> ChatMessage {
	ChatMessage {
		reply: Some(ChatReply { message_id: reply_to.into(), preview: None }),
		..message(id, "product")
	}
}

fn stored(stored_id: &str, author: ChatMessageAuthor) -> Option<ChatStoredMessage> {
	Some(ChatStoredMessage { stored_id: stored_id.into(), author })
}

/// A room that holds `id` at its pushed id.
fn pushed(id: &str, author: ChatMessageAuthor) -> ChatFeedMatches {
	ChatFeedMatches { pushed: stored(&format!("{CHAT}/{id}"), author), bare: None }
}

/// A room that holds `id` at the product's id itself.
fn bare(id: &str, author: ChatMessageAuthor) -> ChatFeedMatches {
	ChatFeedMatches { pushed: None, bare: stored(id, author) }
}

fn hosted(target: ChatFeedMatches) -> ChatFeedRoomSnapshot {
	ChatFeedRoomSnapshot {
		chat_key: CHAT.into(),
		persist: true,
		target,
		reply_to: ChatFeedMatches::default(),
	}
}

fn decide_from(
	update: ChatFeedUpdate,
	room: Option<&ChatFeedRoomSnapshot>,
) -> Result<ChatFeedDecision, ChatFeedSnapshotMismatch> {
	chat_feed_decision(&prepare_chat_feed_update(update), room)
}

fn decide(update: ChatFeedUpdate, room: ChatFeedRoomSnapshot) -> ChatFeedDecision {
	decide_from(update, Some(&room)).expect("the snapshot answers its read")
}

fn applied(write: ChatFeedWrite) -> ChatFeedDecision {
	ChatFeedDecision::Apply { write }
}

fn refused(error: HostChatUpdateFeedError) -> ChatFeedDecision {
	ChatFeedDecision::Refuse { error }
}

fn edited(id: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::Edited {
		message_id: id.into(),
		body: ChatMessageBody::Text { text: "b".into() },
		edited_at: 7,
	}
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
fn the_read_names_the_target_and_the_reply() {
	assert_eq!(
		prepare_chat_feed_update(ChatFeedUpdate::New(replying("m1", "q1"))).read(),
		&ChatFeedRead { message_id: "m1".into(), reply_to: Some("q1".into()) }
	);
	assert_eq!(
		prepare_chat_feed_update(ChatFeedUpdate::Deleted { message_id: "m1".into() }).read(),
		&ChatFeedRead { message_id: "m1".into(), reply_to: None }
	);
}

#[test]
fn a_new_message_is_stored_under_the_pushed_id_with_a_reply_the_room_holds() {
	let mut room = hosted(ChatFeedMatches::default());
	room.reply_to = pushed("q1", ChatMessageAuthor::User);

	assert_eq!(
		decide(ChatFeedUpdate::New(replying("m1", "q1")), room),
		applied(ChatFeedWrite::Insert {
			stored_id: "chat-a/m1".into(),
			reply_to: Some("chat-a/q1".into())
		})
	);
}

#[test]
fn a_new_message_takes_a_reply_the_room_holds_at_its_bare_id() {
	let mut room = hosted(ChatFeedMatches::default());
	room.reply_to = bare("q1", ChatMessageAuthor::User);

	assert_eq!(
		decide(ChatFeedUpdate::New(replying("m1", "q1")), room),
		applied(ChatFeedWrite::Insert {
			stored_id: "chat-a/m1".into(),
			reply_to: Some("q1".into())
		})
	);
}

#[test]
fn a_new_message_that_replies_to_a_message_the_room_lacks_is_stored_without_the_reply() {
	assert_eq!(
		decide(ChatFeedUpdate::New(replying("m1", "gone")), hosted(ChatFeedMatches::default())),
		applied(ChatFeedWrite::Insert { stored_id: "chat-a/m1".into(), reply_to: None })
	);
}

// A retry of `New` after a lost answer is refused, as on the first apply of a
// message the room holds: the contract has no idempotent `New`.
#[test]
fn a_new_message_with_an_id_the_room_holds_is_a_duplicate() {
	for holder in [ChatMessageAuthor::Product, ChatMessageAuthor::User] {
		assert_eq!(
			decide(ChatFeedUpdate::New(message("m1", "product")), hosted(bare("m1", holder))),
			refused(HostChatUpdateFeedError::DuplicateMessage)
		);
	}
}

// The snapshot carries both matches, so the core, not the host, keeps the
// pushed id ahead of the bare id.
#[test]
fn a_pushed_message_wins_over_a_bare_one() {
	let room = hosted(ChatFeedMatches {
		pushed: stored("chat-a/m1", ChatMessageAuthor::Product),
		bare: stored("m1", ChatMessageAuthor::User),
	});

	assert_eq!(
		decide(ChatFeedUpdate::Deleted { message_id: "m1".into() }, room),
		applied(ChatFeedWrite::Delete { stored_id: "chat-a/m1".into() })
	);
}

#[test]
fn a_product_cannot_write_or_react_as_the_user_in_a_room_the_host_stores() {
	let mut quoting = message("m1", "product");
	quoting.reply = Some(ChatReply {
		message_id: "u1".into(),
		preview: Some(ChatReplyPreview {
			origin: ChatMessageOrigin { participant_id: "user".into() },
			body: ChatMessageBody::Text { text: "q".into() },
		}),
	});
	let mut counted = message("m1", "product");
	counted.reactions = vec![ChatReactionSummary {
		emoji: "👍".into(),
		count: 1,
		reacted_by_user: true,
		unseen: false,
	}];
	let updates = [
		ChatFeedUpdate::New(message("m1", "user")),
		ChatFeedUpdate::New(quoting),
		ChatFeedUpdate::Replaced(counted),
		placed("m1", "user"),
		removed("m1", "user"),
	];

	for update in updates {
		assert_eq!(
			decide(update, hosted(pushed("m1", ChatMessageAuthor::Product))),
			refused(HostChatUpdateFeedError::NotOwner)
		);
	}
}

// The core read the configuration before it read the snapshot. The snapshot's
// configuration is the one the write checks, so it decides.
#[test]
fn the_configuration_in_the_snapshot_decides() {
	let mut room = hosted(ChatFeedMatches::default());
	assert_eq!(
		decide(placed("m1", "user"), room.clone()),
		refused(HostChatUpdateFeedError::NotOwner)
	);

	room.persist = false;
	assert_eq!(decide(placed("m1", "user"), room), applied(ChatFeedWrite::ShowOnly));
}

#[test]
fn a_room_the_product_does_not_host_is_an_unknown_room() {
	assert_eq!(
		decide_from(ChatFeedUpdate::Deleted { message_id: "m1".into() }, None),
		Ok(refused(HostChatUpdateFeedError::UnknownRoom))
	);
}

// A host that answers a message at an id the core did not ask for would make
// the core decide about another message, also in a room the product stores.
#[test]
fn a_message_at_another_id_is_a_mismatch() {
	let at_other_id = hosted(pushed("m2", ChatMessageAuthor::Product));
	let in_another_chat = hosted(ChatFeedMatches {
		pushed: stored("chat-b/m1", ChatMessageAuthor::Product),
		bare: None,
	});
	let mut unasked_reply = hosted(ChatFeedMatches::default());
	unasked_reply.reply_to = bare("q1", ChatMessageAuthor::User);
	let mut shown_only = at_other_id.clone();
	shown_only.persist = false;

	for room in [at_other_id, in_another_chat, unasked_reply, shown_only] {
		assert_eq!(
			decide_from(ChatFeedUpdate::New(message("m1", "product")), Some(&room)),
			Err(ChatFeedSnapshotMismatch),
			"{room:?}"
		);
	}
}

#[test]
fn a_change_to_a_message_the_room_lacks_is_an_unknown_message() {
	let updates = [
		edited("nope"),
		ChatFeedUpdate::Replaced(message("nope", "product")),
		ChatFeedUpdate::Deleted { message_id: "nope".into() },
		ChatFeedUpdate::StatusChanged {
			message_id: "nope".into(),
			status: ChatMessageStatus::Read,
		},
		placed("nope", "contact"),
		removed("nope", "contact"),
	];

	for update in updates {
		assert_eq!(
			decide(update, hosted(ChatFeedMatches::default())),
			refused(HostChatUpdateFeedError::UnknownMessage)
		);
	}
}

#[test]
fn a_product_changes_only_the_messages_it_wrote() {
	let updates = [
		edited("u1"),
		ChatFeedUpdate::Replaced(message("u1", "product")),
		ChatFeedUpdate::Deleted { message_id: "u1".into() },
	];

	for author in [ChatMessageAuthor::User, ChatMessageAuthor::Other] {
		for update in updates.clone() {
			assert_eq!(
				decide(update, hosted(bare("u1", author))),
				refused(HostChatUpdateFeedError::NotOwner)
			);
		}
	}
}

#[test]
fn an_edit_marks_the_message_edited_and_a_replacement_does_not() {
	let target = || hosted(pushed("m1", ChatMessageAuthor::Product));

	assert_eq!(
		decide(edited("m1"), target()),
		applied(ChatFeedWrite::Edit { stored_id: "chat-a/m1".into(), edited_at: 7 })
	);
	assert_eq!(
		decide(ChatFeedUpdate::Replaced(message("m1", "product")), target()),
		applied(ChatFeedWrite::Replace { stored_id: "chat-a/m1".into(), reply_to: None })
	);
	assert_eq!(
		decide(ChatFeedUpdate::Deleted { message_id: "m1".into() }, target()),
		applied(ChatFeedWrite::Delete { stored_id: "chat-a/m1".into() })
	);
}

#[test]
fn a_reaction_keeps_its_participant_on_any_message_of_the_room() {
	for author in [ChatMessageAuthor::Product, ChatMessageAuthor::User] {
		let target = || hosted(bare("u1", author));
		assert_eq!(
			decide(placed("u1", "contact"), target()),
			applied(ChatFeedWrite::PlaceReaction {
				stored_id: "u1".into(),
				participant_id: "contact".into(),
				emoji: "👍".into(),
			})
		);
		assert_eq!(
			decide(removed("u1", "product"), target()),
			applied(ChatFeedWrite::RemoveReaction {
				stored_id: "u1".into(),
				participant_id: "product".into(),
				emoji: "👍".into(),
			})
		);
	}
}

#[test]
fn a_status_changes_a_message_of_the_user_and_nothing_else() {
	let update = || ChatFeedUpdate::StatusChanged {
		message_id: "u1".into(),
		status: ChatMessageStatus::Sent,
	};

	assert_eq!(
		decide(update(), hosted(bare("u1", ChatMessageAuthor::User))),
		applied(ChatFeedWrite::SetStatus {
			stored_id: "u1".into(),
			status: ChatMessageStatus::Sent
		})
	);
	assert_eq!(
		decide(update(), hosted(bare("u1", ChatMessageAuthor::Product))),
		applied(ChatFeedWrite::Nothing)
	);
}
