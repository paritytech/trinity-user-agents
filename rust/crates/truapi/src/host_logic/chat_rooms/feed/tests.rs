use super::{
	ChatFeedChange, ChatFeedDecision, ChatFeedFacts, PreparedChatFeedUpdate, ChatFeedWrite,
	ChatMessageAuthor, ChatStoredMessage, ChatStoredMessageIds, prepare_chat_feed_update,
	chat_feed_decision,
};
use crate::latest::{
	ChatFeedUpdate, ChatMessage, ChatMessageBody, ChatMessageOrigin, ChatMessageStatus,
	ChatReactionSummary, ChatReply, ChatReplyPreview, HostChatUpdateFeedError,
};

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

fn stored(stored_id: &str, author: ChatMessageAuthor) -> Option<ChatStoredMessage> {
	Some(ChatStoredMessage { stored_id: stored_id.into(), author })
}

fn hosted(target: Option<ChatStoredMessage>) -> ChatFeedFacts {
	ChatFeedFacts { persist: true, room_exists: true, target, reply_target_id: None }
}

fn decide(update: ChatFeedUpdate, facts: ChatFeedFacts) -> ChatFeedDecision {
	chat_feed_decision(prepare_chat_feed_update(CHAT, update), facts)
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
fn a_prepared_update_names_the_pushed_and_bare_ids_of_the_message_and_its_reply() {
	let mut new = message("m1", "product");
	new.reply = Some(ChatReply { message_id: "q1".into(), preview: None });

	assert_eq!(
		prepare_chat_feed_update(CHAT, ChatFeedUpdate::New(new)),
		PreparedChatFeedUpdate {
			change: ChatFeedChange::New,
			target: ChatStoredMessageIds { pushed_id: "chat-a/m1".into(), bare_id: "m1".into() },
			reply_to: Some(ChatStoredMessageIds {
				pushed_id: "chat-a/q1".into(),
				bare_id: "q1".into()
			}),
			names_the_user: false,
		}
	);
}

#[test]
fn a_new_message_is_stored_under_the_pushed_id_with_a_reply_the_room_holds() {
	let mut new = message("m1", "contact");
	new.reply = Some(ChatReply { message_id: "q1".into(), preview: None });
	let mut facts = hosted(None);
	facts.reply_target_id = Some("chat-a/q1".into());

	assert_eq!(
		decide(ChatFeedUpdate::New(new), facts),
		applied(ChatFeedWrite::Insert {
			stored_id: "chat-a/m1".into(),
			reply_to: Some("chat-a/q1".into())
		})
	);
}

#[test]
fn a_new_message_that_replies_to_a_message_the_room_lacks_is_stored_without_the_reply() {
	let mut new = message("m1", "product");
	new.reply = Some(ChatReply { message_id: "gone".into(), preview: None });

	assert_eq!(
		decide(ChatFeedUpdate::New(new), hosted(None)),
		applied(ChatFeedWrite::Insert { stored_id: "chat-a/m1".into(), reply_to: None })
	);
}

// A retry of `New` after a lost answer is refused, as on the first apply of a
// message the room holds: the contract has no idempotent `New`.
#[test]
fn a_new_message_with_an_id_the_room_holds_is_a_duplicate() {
	for holder in [ChatMessageAuthor::Product, ChatMessageAuthor::User] {
		assert_eq!(
			decide(ChatFeedUpdate::New(message("m1", "product")), hosted(stored("m1", holder))),
			refused(HostChatUpdateFeedError::DuplicateMessage)
		);
	}
}

#[test]
fn a_product_cannot_write_or_react_as_the_user_in_a_room_the_host_stores() {
	let mut quoting = message("m2", "product");
	quoting.reply = Some(ChatReply {
		message_id: "u1".into(),
		preview: Some(ChatReplyPreview {
			origin: ChatMessageOrigin { participant_id: "user".into() },
			body: ChatMessageBody::Text { text: "q".into() },
		}),
	});
	let mut counted = message("m3", "product");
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
			decide(update, hosted(stored("chat-a/m1", ChatMessageAuthor::Product))),
			refused(HostChatUpdateFeedError::NotOwner)
		);
	}
}

#[test]
fn a_room_the_product_stores_takes_the_update_and_stores_nothing() {
	let facts =
		ChatFeedFacts { persist: false, room_exists: true, target: None, reply_target_id: None };

	assert_eq!(
		decide(ChatFeedUpdate::New(message("u9", "user")), facts),
		applied(ChatFeedWrite::ShowOnly)
	);
}

#[test]
fn a_room_gone_before_the_write_is_an_unknown_room() {
	let facts =
		ChatFeedFacts { persist: true, room_exists: false, target: None, reply_target_id: None };

	assert_eq!(
		decide(ChatFeedUpdate::Deleted { message_id: "m1".into() }, facts),
		refused(HostChatUpdateFeedError::UnknownRoom)
	);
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
		assert_eq!(decide(update, hosted(None)), refused(HostChatUpdateFeedError::UnknownMessage));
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
				decide(update, hosted(stored("u1", author))),
				refused(HostChatUpdateFeedError::NotOwner)
			);
		}
	}
}

#[test]
fn an_edit_marks_the_message_edited_and_a_replacement_does_not() {
	let target = || hosted(stored("chat-a/m1", ChatMessageAuthor::Product));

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
		let target = || hosted(stored("u1", author));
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
		decide(update(), hosted(stored("u1", ChatMessageAuthor::User))),
		applied(ChatFeedWrite::SetStatus {
			stored_id: "u1".into(),
			status: ChatMessageStatus::Sent
		})
	);
	assert_eq!(
		decide(update(), hosted(stored("u1", ChatMessageAuthor::Product))),
		applied(ChatFeedWrite::Nothing)
	);
}
