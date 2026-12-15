//! What a host reads and writes when the core decides a feed update.
//!
//! The core reads a snapshot of the room, decides with the chat room rules,
//! and asks the host to apply the write only if the room still reads as that
//! snapshot. The host never decides: it reads, compares and writes.

use crate::latest::ChatFeedUpdate;
use parity_scale_codec::{Decode, Encode};

use super::{
	ChatFeedDecision, ChatFeedWrite, ChatStoredMessage,
	feed::{ChatFeedFacts, ChatStoredMessageIds, chat_feed_lookup, decide_chat_feed_update},
};

/// The messages a host reads for one feed update, named by the ids the
/// product gave them.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatFeedRead {
	/// The id of the message the update names.
	pub message_id: String,
	/// The id of the message that a `New` or `Replaced` message replies to.
	pub reply_to: Option<String>,
}

/// What the host holds for one [`ChatFeedRead`], at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatFeedSnapshot {
	/// The room, or `None` when the product hosts no room with that id.
	pub room: Option<ChatFeedRoomSnapshot>,
}

/// A room that the product hosts, with the messages of one [`ChatFeedRead`].
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatFeedMatches {
	/// The message at
	/// [`chat_stored_message_id`](super::chat_stored_message_id)`(chat_key, id)`.
	pub pushed: Option<ChatStoredMessage>,
	/// The message at the product's id itself.
	pub bare: Option<ChatStoredMessage>,
}

/// A write that the host makes only if the room still reads as `expected`.
#[derive(Debug, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatFeedApply {
	/// What to read again inside the write transaction.
	pub read: ChatFeedRead,
	/// The snapshot the core decided from.
	pub expected: ChatFeedSnapshot,
	/// The change to the store.
	pub write: ChatFeedWrite,
	/// The update, whose body the write stores.
	pub update: ChatFeedUpdate,
}

/// What the host did with a [`ChatFeedApply`].
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatFeedApplyOutcome {
	/// The room read as expected. The host wrote and committed.
	Committed,
	/// The room no longer reads as expected. The host wrote nothing.
	Changed {
		/// What the room reads as now.
		current: ChatFeedSnapshot,
	},
}

/// A snapshot that does not answer its read: it holds a message at an id
/// that the read did not name.
#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub struct ChatFeedSnapshotMismatch;

/// What the host reads for `update`.
///
/// It names the message the update changes and the message a new or replaced
/// message replies to, by the ids the product gave.
pub fn chat_feed_read(update: &ChatFeedUpdate) -> ChatFeedRead {
	let (message_id, reply) = match update {
		ChatFeedUpdate::New(message) | ChatFeedUpdate::Replaced(message) => {
			(&message.message_id, message.reply.as_ref().map(|reply| reply.message_id.clone()))
		},
		ChatFeedUpdate::Edited { message_id, .. } |
		ChatFeedUpdate::ReactionPlaced { message_id, .. } |
		ChatFeedUpdate::ReactionRemoved { message_id, .. } |
		ChatFeedUpdate::StatusChanged { message_id, .. } |
		ChatFeedUpdate::Deleted { message_id } => (message_id, None),
	};
	ChatFeedRead { message_id: message_id.clone(), reply_to: reply }
}

/// Decide `update` from a snapshot of its room, with the chat room rules.
///
/// The room's `persist` comes from the snapshot, so a write checks the
/// configuration it was decided with. A pushed id takes precedence over a
/// bare id. A snapshot whose messages sit at ids that the read did not name
/// is a mismatch.
pub fn decide_chat_feed_from_snapshot(
	update: ChatFeedUpdate,
	snapshot: &ChatFeedSnapshot,
) -> Result<ChatFeedDecision, ChatFeedSnapshotMismatch> {
	let Some(room) = &snapshot.room else {
		let lookup = chat_feed_lookup("", update);
		let facts =
			ChatFeedFacts { persist: false, room_exists: false, target: None, reply_target_id: None };
		return Ok(decide_chat_feed_update(lookup, facts));
	};
	let lookup = chat_feed_lookup(&room.chat_key, update);
	let target = first_match(&room.target, Some(&lookup.target))?;
	let reply_target = first_match(&room.reply_to, lookup.reply_to.as_ref())?;
	let facts = ChatFeedFacts {
		persist: room.persist,
		room_exists: true,
		target,
		reply_target_id: reply_target.map(|reply| reply.stored_id),
	};
	Ok(decide_chat_feed_update(lookup, facts))
}

fn first_match(
	matches: &ChatFeedMatches,
	ids: Option<&ChatStoredMessageIds>,
) -> Result<Option<ChatStoredMessage>, ChatFeedSnapshotMismatch> {
	let at = |found: &Option<ChatStoredMessage>, id: Option<&String>| match (found, id) {
		(None, _) => true,
		(Some(message), Some(id)) => &message.stored_id == id,
		(Some(_), None) => false,
	};
	if !at(&matches.pushed, ids.map(|ids| &ids.pushed_id)) ||
		!at(&matches.bare, ids.map(|ids| &ids.bare_id))
	{
		return Err(ChatFeedSnapshotMismatch);
	}
	Ok(matches.pushed.clone().or_else(|| matches.bare.clone()))
}

#[cfg(test)]
mod tests;
