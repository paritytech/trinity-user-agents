//! What one feed update does to a room the host stores.
//!
//! The host reads the facts of its room inside one write transaction, calls
//! [`chat_feed_decision`], writes the answer and commits. Nothing here calls
//! back into the host or keeps state.

use crate::latest::{ChatFeedUpdate, ChatMessageStatus, HostChatUpdateFeedError};

use super::chat_stored_message_id;

/// The messages a host reads for one feed update, named by the ids the
/// product gave them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatFeedRead {
	/// The id of the message the update names.
	pub message_id: String,
	/// The id of the message that a `New` or `Replaced` message replies to.
	pub reply_to: Option<String>,
}

/// What the host holds for one [`ChatFeedRead`], at one moment, in a room
/// that the product hosts. A store answers `None` for a room that the product
/// does not host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatFeedRoomSnapshot {
	/// The host's text form of the id of the room's chat.
	pub chat_key: String,
	/// The host stores the messages of the room: its configuration, as the
	/// host keeps it now, does not have `product_source`.
	pub persist: bool,
	/// The messages of this room at the ids of `ChatFeedRead::message_id`.
	pub target: ChatFeedMatches,
	/// The messages of this room at the ids of `ChatFeedRead::reply_to`. Both
	/// are `None` when the read names no reply.
	pub reply_to: ChatFeedMatches,
}

/// The messages a room holds at the two ids of one product message id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatFeedMatches {
	/// The message at
	/// [`chat_stored_message_id`](super::chat_stored_message_id)`(chat_key, id)`.
	pub pushed: Option<ChatStoredMessage>,
	/// The message at the product's id itself.
	pub bare: Option<ChatStoredMessage>,
}

/// Who wrote a message the host stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatMessageAuthor {
	/// The host's user, through the host.
	User,
	/// The product of the room, as any of its participants.
	Product,
	/// Anyone else, such as the host itself.
	Other,
}

/// A message that the host found at one of the ids of a [`ChatFeedRead`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatStoredMessage {
	/// The id under which the host stores the message.
	pub stored_id: String,
	/// Who wrote it.
	pub author: ChatMessageAuthor,
}

/// The change one feed update makes to the store of a host.
///
/// A store makes the write in the transaction in which it checks the facts
/// the decision used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatFeedWrite {
	/// Store the message of `New` under `stored_id`, written by the product
	/// as its origin says, new and unread, with its own time and status.
	Insert {
		/// The id to store the message under.
		stored_id: String,
		/// The stored id of the message it replies to. `None` when it replies
		/// to none, or to a message the room does not hold.
		reply_to: Option<String>,
	},
	/// Replace the body of the message with the body of `Edited`, keep what
	/// it replies to, mark it edited at `edited_at`, and keep exactly one
	/// earlier revision of it: the replaced body.
	Edit {
		/// The stored id of the message.
		stored_id: String,
		/// Milliseconds since the Unix epoch.
		edited_at: u64,
	},
	/// Replace the body and the reply of the message with those of
	/// `Replaced`, in the same place. The edit mark of the message stays as
	/// it is.
	Replace {
		/// The stored id of the message.
		stored_id: String,
		/// The stored id of the message it replies to. `None` when it replies
		/// to none, or to a message the room does not hold.
		reply_to: Option<String>,
	},
	/// Keep the reaction of this participant with this emoji on the message.
	/// Placing it again changes nothing.
	PlaceReaction {
		/// The stored id of the message.
		stored_id: String,
		/// The participant.
		participant_id: String,
		/// The emoji.
		emoji: String,
	},
	/// Remove the reaction of this participant with this emoji from the
	/// message, if the host holds it.
	RemoveReaction {
		/// The stored id of the message.
		stored_id: String,
		/// The participant.
		participant_id: String,
		/// The emoji.
		emoji: String,
	},
	/// Set the status of a message of the user.
	SetStatus {
		/// The stored id of the message.
		stored_id: String,
		/// The status, as the product sent it.
		status: ChatMessageStatus,
	},
	/// Remove the message with its reactions, its revisions and its unread
	/// mark. The chat list then shows the newest message that is left.
	Delete {
		/// The stored id of the message.
		stored_id: String,
	},
	/// Store nothing: the update is accepted and changes nothing the host
	/// stores.
	Nothing,
}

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
}

#[cfg(not(target_arch = "wasm32"))]
impl crate::host_internal::chat_store::PreparedChatFeedUpdateExt for PreparedChatFeedUpdate {
	fn update(&self) -> &ChatFeedUpdate {
		&self.update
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
/// message of someone else is `NotOwner`.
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
		return Ok(apply(ChatFeedWrite::Nothing));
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
