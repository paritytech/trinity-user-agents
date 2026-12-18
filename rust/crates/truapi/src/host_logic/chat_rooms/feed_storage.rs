//! What a host reads and writes when the core decides a feed update.
//!
//! The core reads a snapshot of the room, decides with the chat room rules,
//! and asks the host to apply the write only if the room still reads as that
//! snapshot. The host never decides: it reads, compares and writes.

use crate::latest::{ChatFeedUpdate, ChatMessageStatus};
use parity_scale_codec::{Decode, Encode};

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

/// What the host holds for one [`ChatFeedRead`], at one moment, in a room
/// that the product hosts. A store answers `None` for a room that the product
/// does not host.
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
	pub expected: Option<ChatFeedRoomSnapshot>,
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
		current: Option<ChatFeedRoomSnapshot>,
	},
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

/// A message that the host found at one of the ids of a [`ChatFeedRead`].
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatStoredMessage {
	/// The id under which the host stores the message.
	pub stored_id: String,
	/// Who wrote it.
	pub author: ChatMessageAuthor,
}

/// The change one feed update makes to the store of a host.
///
/// A store makes the write in the transaction in which it checks the facts
/// the core decided from.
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
