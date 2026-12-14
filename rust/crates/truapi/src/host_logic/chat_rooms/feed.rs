//! What one `ChatFeedUpdate` does to the messages a host stores.

use crate::latest::{ChatFeedUpdate, ChatMessageStatus, HostChatUpdateFeedError};
use parity_scale_codec::{Decode, Encode};

use super::message_id::{chat_stored_message_candidates, chat_stored_message_id};

/// What a host reads before it decides a feed update, and what the decision
/// needs from the update.
///
/// [`chat_feed_lookup`] makes it from the update, so the update crosses the
/// binding once. The decision then takes only this lookup and the facts.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatFeedLookup {
	/// The id under which the host stores the message the update names when
	/// the product pushed it. `New` stores the message under it.
	pub stored_id: String,
	/// The kind of the update, with the values of the update that the
	/// decision uses.
	pub change: ChatFeedChange,
	/// The stored ids of the message the update names, in the order the
	/// host looks them up among the messages of the room. For `New`, a
	/// message at any of them makes the update a duplicate.
	pub target_candidates: Vec<String>,
	/// The stored ids of the message that a `New` or `Replaced` message
	/// replies to, in lookup order. Empty when it replies to none.
	pub reply_candidates: Vec<String>,
	/// The update names the host's user as an author or a reactor.
	pub names_the_user: bool,
}

/// The kind of a feed update and the values of it that the decision uses.
///
/// The body of a message stays with the host: it writes the body of its own
/// copy of the update.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatFeedChange {
	/// `New`.
	New,
	/// `Edited`.
	Edited {
		/// Milliseconds since the Unix epoch.
		edited_at: u64,
	},
	/// `ReactionPlaced`.
	ReactionPlaced {
		/// The participant who reacted.
		participant_id: String,
		/// The emoji, already normalized by the core.
		emoji: String,
	},
	/// `ReactionRemoved`.
	ReactionRemoved {
		/// The participant who removed the reaction.
		participant_id: String,
		/// The emoji, already normalized by the core.
		emoji: String,
	},
	/// `StatusChanged`.
	StatusChanged {
		/// The new status.
		status: ChatMessageStatus,
	},
	/// `Replaced`.
	Replaced,
	/// `Deleted`.
	Deleted,
}

/// Who wrote a message the host stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatMessageAuthor {
	/// The host's user, through the host.
	User,
	/// The product of the room, as any of its participants.
	Product,
	/// Anyone else, such as the host itself.
	Other,
}

/// A message that the host found at one of the candidates of a lookup.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatStoredMessage {
	/// The id under which the host stores the message.
	pub stored_id: String,
	/// Who wrote it.
	pub author: ChatMessageAuthor,
}

/// What the host read inside its write transaction, for one feed update.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatFeedFacts {
	/// The host stores the messages of the room: the `persist` that the core
	/// passed with the update.
	pub persist: bool,
	/// The room still exists and belongs to the product. The core read it
	/// before the call, but the room can be gone by the time the host
	/// writes.
	pub room_exists: bool,
	/// The first message of `target_candidates` that the room holds.
	pub target: Option<ChatStoredMessage>,
	/// The first message of `reply_candidates` that the room holds.
	pub reply_target: Option<ChatStoredMessage>,
}

/// What a host does with one feed update.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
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

/// The change one feed update makes to the store of a host.
///
/// Every write happens in the transaction in which the host read the facts.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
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
	/// The product stores the messages of the room. Store nothing; show the
	/// update on an open room screen and in the chat list preview only.
	ShowOnly,
}

/// What a host reads to decide `update` in the room whose chat has the text
/// form `chat_key`.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn chat_feed_lookup(chat_key: &str, update: ChatFeedUpdate) -> ChatFeedLookup {
	let names_the_user = update.names_the_user();
	let message_id = match &update {
		ChatFeedUpdate::New(message) | ChatFeedUpdate::Replaced(message) => &message.message_id,
		ChatFeedUpdate::Edited { message_id, .. } |
		ChatFeedUpdate::ReactionPlaced { message_id, .. } |
		ChatFeedUpdate::ReactionRemoved { message_id, .. } |
		ChatFeedUpdate::StatusChanged { message_id, .. } |
		ChatFeedUpdate::Deleted { message_id } => message_id,
	};
	let stored_id = chat_stored_message_id(chat_key, message_id);
	let candidates = |message_id: &str| chat_stored_message_candidates(chat_key, message_id);
	let reply_candidates = |reply_to: Option<&str>| reply_to.map(candidates).unwrap_or_default();
	let (change, target, reply) = match update {
		ChatFeedUpdate::New(message) => {
			let reply_to = message.reply.as_ref().map(|reply| reply.message_id.as_str());
			(ChatFeedChange::New, candidates(&message.message_id), reply_candidates(reply_to))
		},
		ChatFeedUpdate::Edited { message_id, edited_at, .. } => {
			(ChatFeedChange::Edited { edited_at }, candidates(&message_id), Vec::new())
		},
		ChatFeedUpdate::ReactionPlaced { message_id, participant_id, emoji } => (
			ChatFeedChange::ReactionPlaced { participant_id, emoji },
			candidates(&message_id),
			Vec::new(),
		),
		ChatFeedUpdate::ReactionRemoved { message_id, participant_id, emoji } => (
			ChatFeedChange::ReactionRemoved { participant_id, emoji },
			candidates(&message_id),
			Vec::new(),
		),
		ChatFeedUpdate::StatusChanged { message_id, status } => {
			(ChatFeedChange::StatusChanged { status }, candidates(&message_id), Vec::new())
		},
		ChatFeedUpdate::Replaced(message) => {
			let reply_to = message.reply.as_ref().map(|reply| reply.message_id.as_str());
			(ChatFeedChange::Replaced, candidates(&message.message_id), reply_candidates(reply_to))
		},
		ChatFeedUpdate::Deleted { message_id } => {
			(ChatFeedChange::Deleted, candidates(&message_id), Vec::new())
		},
	};
	ChatFeedLookup {
		stored_id,
		change,
		target_candidates: target,
		reply_candidates: reply,
		names_the_user,
	}
}

/// Decide one feed update from its lookup and the facts the host read.
///
/// The checks run in this order: the room, the user, then the message. For a
/// change to a message, an unknown message is `UnknownMessage` before a
/// message of someone else is `NotOwner`. A room that the product stores
/// takes the update as it comes, with no check, and the host shows it only.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn decide_chat_feed_update(lookup: ChatFeedLookup, facts: ChatFeedFacts) -> ChatFeedDecision {
	use ChatFeedChange::*;

	if !facts.room_exists {
		return refuse(HostChatUpdateFeedError::UnknownRoom);
	}
	if !facts.persist {
		return apply(ChatFeedWrite::ShowOnly);
	}
	if lookup.names_the_user {
		return refuse(HostChatUpdateFeedError::NotOwner);
	}
	let reply_to = facts.reply_target.map(|reply| reply.stored_id);
	let Some(target) = facts.target else {
		return match lookup.change {
			New => apply(ChatFeedWrite::Insert { stored_id: lookup.stored_id, reply_to }),
			Edited { .. } |
			ReactionPlaced { .. } |
			ReactionRemoved { .. } |
			StatusChanged { .. } |
			Replaced |
			Deleted => refuse(HostChatUpdateFeedError::UnknownMessage),
		};
	};
	let stored_id = target.stored_id;
	let written_by_product = target.author == ChatMessageAuthor::Product;
	match lookup.change {
		New => refuse(HostChatUpdateFeedError::DuplicateMessage),
		Edited { .. } | Replaced | Deleted if !written_by_product => {
			refuse(HostChatUpdateFeedError::NotOwner)
		},
		Edited { edited_at } => apply(ChatFeedWrite::Edit { stored_id, edited_at }),
		Replaced => apply(ChatFeedWrite::Replace { stored_id, reply_to }),
		Deleted => apply(ChatFeedWrite::Delete { stored_id }),
		ReactionPlaced { participant_id, emoji } => {
			apply(ChatFeedWrite::PlaceReaction { stored_id, participant_id, emoji })
		},
		ReactionRemoved { participant_id, emoji } => {
			apply(ChatFeedWrite::RemoveReaction { stored_id, participant_id, emoji })
		},
		StatusChanged { status } if target.author == ChatMessageAuthor::User => {
			apply(ChatFeedWrite::SetStatus { stored_id, status })
		},
		StatusChanged { .. } => apply(ChatFeedWrite::Nothing),
	}
}

fn refuse(error: HostChatUpdateFeedError) -> ChatFeedDecision {
	ChatFeedDecision::Refuse { error }
}

fn apply(write: ChatFeedWrite) -> ChatFeedDecision {
	ChatFeedDecision::Apply { write }
}

#[cfg(test)]
mod tests;
