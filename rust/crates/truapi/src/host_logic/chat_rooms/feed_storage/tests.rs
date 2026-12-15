use super::{
	ChatFeedMatches, ChatFeedRead, ChatFeedRoomSnapshot, ChatFeedSnapshot,
	ChatFeedSnapshotMismatch, chat_feed_read, decide_chat_feed_from_snapshot,
};
use crate::{
	host_logic::chat_rooms::{
		ChatFeedDecision, ChatFeedWrite, ChatMessageAuthor, ChatStoredMessage,
	},
	latest::{
		ChatFeedUpdate, ChatMessage, ChatMessageBody, ChatMessageOrigin, ChatMessageStatus,
		ChatReply, HostChatUpdateFeedError,
	},
};

fn new_message(id: &str, reply_to: Option<&str>) -> ChatFeedUpdate {
	ChatFeedUpdate::New(ChatMessage {
		message_id: id.into(),
		origin: ChatMessageOrigin { participant_id: "product".into() },
		timestamp: 1,
		body: ChatMessageBody::Text { text: "hi".into() },
		status: ChatMessageStatus::Sent,
		reply: reply_to.map(|id| ChatReply { message_id: id.into(), preview: None }),
		edited_at: None,
		reactions: Vec::new(),
		request: false,
	})
}

fn stored(stored_id: &str, author: ChatMessageAuthor) -> Option<ChatStoredMessage> {
	Some(ChatStoredMessage { stored_id: stored_id.into(), author })
}

fn room(target: ChatFeedMatches, reply_to: ChatFeedMatches) -> ChatFeedSnapshot {
	ChatFeedSnapshot {
		room: Some(ChatFeedRoomSnapshot {
			chat_key: "chat-a".into(),
			persist: true,
			target,
			reply_to,
		}),
	}
}

#[test]
fn the_read_names_the_target_and_the_reply() {
	assert_eq!(
		chat_feed_read(&new_message("m1", Some("q1"))),
		ChatFeedRead { message_id: "m1".into(), reply_to: Some("q1".into()) }
	);
	assert_eq!(
		chat_feed_read(&ChatFeedUpdate::Deleted { message_id: "m1".into() }),
		ChatFeedRead { message_id: "m1".into(), reply_to: None }
	);
}

// The snapshot carries both matches, so the core, not the host, keeps the
// pushed id ahead of the bare id.
#[test]
fn a_pushed_message_wins_over_a_bare_one() {
	let snapshot = room(
		ChatFeedMatches {
			pushed: stored("chat-a/m1", ChatMessageAuthor::Product),
			bare: stored("m1", ChatMessageAuthor::User),
		},
		ChatFeedMatches::default(),
	);
	let delete = ChatFeedUpdate::Deleted { message_id: "m1".into() };

	assert_eq!(
		decide_chat_feed_from_snapshot(delete, &snapshot),
		Ok(ChatFeedDecision::Apply {
			write: ChatFeedWrite::Delete { stored_id: "chat-a/m1".into() }
		})
	);
}

#[test]
fn a_new_message_takes_the_reply_the_room_holds() {
	let snapshot = room(
		ChatFeedMatches::default(),
		ChatFeedMatches { pushed: None, bare: stored("q1", ChatMessageAuthor::User) },
	);

	assert_eq!(
		decide_chat_feed_from_snapshot(new_message("m1", Some("q1")), &snapshot),
		Ok(ChatFeedDecision::Apply {
			write: ChatFeedWrite::Insert {
				stored_id: "chat-a/m1".into(),
				reply_to: Some("q1".into())
			}
		})
	);
}

#[test]
fn a_missing_room_is_an_unknown_room() {
	assert_eq!(
		decide_chat_feed_from_snapshot(
			new_message("m1", None),
			&ChatFeedSnapshot { room: None }
		),
		Ok(ChatFeedDecision::Refuse { error: HostChatUpdateFeedError::UnknownRoom })
	);
}

// A host that answers a message at an id the core did not ask for would make
// the core decide about another message.
#[test]
fn a_message_at_another_id_is_a_mismatch() {
	let at_other_id = room(
		ChatFeedMatches { pushed: stored("chat-b/m1", ChatMessageAuthor::Product), bare: None },
		ChatFeedMatches::default(),
	);
	let unasked_reply = room(
		ChatFeedMatches::default(),
		ChatFeedMatches { pushed: None, bare: stored("q1", ChatMessageAuthor::User) },
	);

	assert_eq!(
		decide_chat_feed_from_snapshot(new_message("m1", None), &at_other_id),
		Err(ChatFeedSnapshotMismatch)
	);
	assert_eq!(
		decide_chat_feed_from_snapshot(new_message("m1", None), &unasked_reply),
		Err(ChatFeedSnapshotMismatch)
	);
}

// The core read the configuration before it read the snapshot. The snapshot's
// configuration is the one the write checks, so it decides.
#[test]
fn the_configuration_in_the_snapshot_decides() {
	let mut snapshot = room(ChatFeedMatches::default(), ChatFeedMatches::default());
	let by_the_user = ChatFeedUpdate::ReactionPlaced {
		message_id: "m1".into(),
		participant_id: "user".into(),
		emoji: "👍".into(),
	};
	let decide = |snapshot: &ChatFeedSnapshot| {
		decide_chat_feed_from_snapshot(by_the_user.clone(), snapshot)
	};

	assert_eq!(
		decide(&snapshot),
		Ok(ChatFeedDecision::Refuse { error: HostChatUpdateFeedError::NotOwner })
	);
	snapshot.room.as_mut().expect("the room exists").persist = false;
	assert_eq!(decide(&snapshot), Ok(ChatFeedDecision::Apply { write: ChatFeedWrite::ShowOnly }));
}
