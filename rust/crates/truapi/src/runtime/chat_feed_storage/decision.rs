//! What one feed update does to a room the store holds, decided from a
//! snapshot the store read.

use truapi::latest::{ChatFeedUpdate, HostChatUpdateFeedError};

use crate::host_logic::chat_rooms::{
	ChatFeedApply, ChatFeedMatches, ChatFeedRead, ChatFeedRoomSnapshot, ChatFeedWrite,
	ChatMessageAuthor, ChatStoredMessage, chat_stored_message_id,
};

/// What one feed update does.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatFeedDecision {
	/// Write nothing and answer `ChatFeedOutcome::Refused` with `error`.
	Refuse {
		/// Why the update does not apply.
		error: HostChatUpdateFeedError,
	},
	/// Write `write`, commit, and answer `ChatFeedOutcome::Applied`.
	Apply {
		/// The change to the store.
		write: ChatFeedWrite,
	},
}

/// A feed update with the messages its decision reads.
///
/// Only [`prepare_chat_feed_update`] makes one, so the read always names the
/// messages of its own update.
#[derive(Debug)]
pub struct PreparedChatFeedUpdate {
	update: ChatFeedUpdate,
	read: ChatFeedRead,
}

impl PreparedChatFeedUpdate {
	/// What the store reads for the update.
	pub fn read(&self) -> &ChatFeedRead {
		&self.read
	}

	/// Ask the store to make `write` only if the room still reads as
	/// `expected`.
	pub fn apply(
		&self,
		expected: Option<ChatFeedRoomSnapshot>,
		write: ChatFeedWrite,
	) -> ChatFeedApply {
		ChatFeedApply { read: self.read.clone(), expected, write, update: self.update.clone() }
	}
}

/// A snapshot that does not answer its read: it holds a message at an id
/// that the read did not name.
#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub struct ChatFeedSnapshotMismatch;

/// Name the messages that the decision of `update` reads: the message it
/// changes and the message a new or replaced message replies to, by the ids
/// the product gave.
pub fn prepare_chat_feed_update(update: ChatFeedUpdate) -> PreparedChatFeedUpdate {
	let (message_id, reply_to) = match &update {
		ChatFeedUpdate::New(message) | ChatFeedUpdate::Replaced(message) => {
			(&message.message_id, message.reply.as_ref().map(|reply| reply.message_id.clone()))
		},
		ChatFeedUpdate::Edited { message_id, .. } |
		ChatFeedUpdate::ReactionPlaced { message_id, .. } |
		ChatFeedUpdate::ReactionRemoved { message_id, .. } |
		ChatFeedUpdate::StatusChanged { message_id, .. } |
		ChatFeedUpdate::Deleted { message_id } => (message_id, None),
	};
	let read = ChatFeedRead { message_id: message_id.clone(), reply_to };
	PreparedChatFeedUpdate { update, read }
}

/// Decide one prepared feed update from a snapshot of its room. `None` is a
/// room that the product does not host.
///
/// The room's `persist` comes from the snapshot, so a write checks the
/// configuration it was decided with. A message at the pushed id takes
/// precedence over one at the bare id. A snapshot whose messages sit at ids
/// that the read did not name is a mismatch.
///
/// The checks run in this order: the room, the user, then the message. For a
/// change to a message, an unknown message is `UnknownMessage` before a
/// message of someone else is `NotOwner`. A room that the product stores
/// takes the update as it comes, with no check, and the host shows it only.
pub fn chat_feed_decision(
	prepared: &PreparedChatFeedUpdate,
	room: Option<&ChatFeedRoomSnapshot>,
) -> Result<ChatFeedDecision, ChatFeedSnapshotMismatch> {
	use ChatFeedUpdate::*;

	let Some(room) = room else {
		return Ok(refuse(HostChatUpdateFeedError::UnknownRoom));
	};
	let ChatFeedRead { message_id, reply_to } = &prepared.read;
	let target = first_match(&room.chat_key, &room.target, Some(message_id.as_str()))?;
	let reply_to = first_match(&room.chat_key, &room.reply_to, reply_to.as_deref())?
		.map(|reply| reply.stored_id.as_str());
	if !room.persist {
		return Ok(apply(ChatFeedWrite::ShowOnly));
	}
	let update = &prepared.update;
	if update.names_the_user() {
		return Ok(refuse(HostChatUpdateFeedError::NotOwner));
	}
	let Some(target) = target else {
		return Ok(match update {
			New(_) => apply(ChatFeedWrite::Insert {
				stored_id: chat_stored_message_id(&room.chat_key, message_id),
				reply_to: reply_to.map(str::to_owned),
			}),
			Edited { .. } |
			ReactionPlaced { .. } |
			ReactionRemoved { .. } |
			StatusChanged { .. } |
			Replaced(_) |
			Deleted { .. } => refuse(HostChatUpdateFeedError::UnknownMessage),
		});
	};
	let stored_id = target.stored_id.clone();
	let written_by_product = target.author == ChatMessageAuthor::Product;
	Ok(match update {
		New(_) => refuse(HostChatUpdateFeedError::DuplicateMessage),
		Edited { .. } | Replaced(_) | Deleted { .. } if !written_by_product => {
			refuse(HostChatUpdateFeedError::NotOwner)
		},
		Edited { edited_at, .. } => apply(ChatFeedWrite::Edit { stored_id, edited_at: *edited_at }),
		Replaced(_) => {
			apply(ChatFeedWrite::Replace { stored_id, reply_to: reply_to.map(str::to_owned) })
		},
		Deleted { .. } => apply(ChatFeedWrite::Delete { stored_id }),
		ReactionPlaced { participant_id, emoji, .. } => apply(ChatFeedWrite::PlaceReaction {
			stored_id,
			participant_id: participant_id.clone(),
			emoji: emoji.clone(),
		}),
		ReactionRemoved { participant_id, emoji, .. } => apply(ChatFeedWrite::RemoveReaction {
			stored_id,
			participant_id: participant_id.clone(),
			emoji: emoji.clone(),
		}),
		StatusChanged { status, .. } if target.author == ChatMessageAuthor::User => {
			apply(ChatFeedWrite::SetStatus { stored_id, status: *status })
		},
		StatusChanged { .. } => apply(ChatFeedWrite::Nothing),
	})
}

/// The message of `matches` that a room holds for the product id `id`: the
/// one at its pushed id, else the one at `id` itself. Each match must sit at
/// the id it stands for, and there is none when `id` is `None`.
fn first_match<'a>(
	chat_key: &str,
	matches: &'a ChatFeedMatches,
	id: Option<&str>,
) -> Result<Option<&'a ChatStoredMessage>, ChatFeedSnapshotMismatch> {
	let pushed_id = id.map(|id| chat_stored_message_id(chat_key, id));
	let at = |found: Option<&ChatStoredMessage>, expected: Option<&str>| {
		found.is_none_or(|message| Some(message.stored_id.as_str()) == expected)
	};
	if !at(matches.pushed.as_ref(), pushed_id.as_deref()) || !at(matches.bare.as_ref(), id) {
		return Err(ChatFeedSnapshotMismatch);
	}
	Ok(matches.pushed.as_ref().or(matches.bare.as_ref()))
}

fn refuse(error: HostChatUpdateFeedError) -> ChatFeedDecision {
	ChatFeedDecision::Refuse { error }
}

fn apply(write: ChatFeedWrite) -> ChatFeedDecision {
	ChatFeedDecision::Apply { write }
}

#[cfg(test)]
mod tests;
