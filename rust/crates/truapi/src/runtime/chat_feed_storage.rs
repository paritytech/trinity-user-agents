//! Feed updates that the core decides through a [`ChatFeedStorage`].
//!
//! The core reads a snapshot, decides with the chat room rules, and asks the
//! store to write only if the room still reads as that snapshot. A store that
//! finds the room changed writes nothing and answers what it reads now, and
//! the core decides again from that. The core asks for a write at most
//! [`APPLY_ATTEMPTS`] times: a room that keeps changing is a store failure.
//!
//! The core never sends a write again after an error, because the store may
//! have committed it. Dropping the future between the read and the write
//! writes nothing; dropping it during the write leaves the outcome to the
//! store.
//!
//! The entry point is [`update_feed_through_storage`].

use truapi::latest::{GenericError, HostChatUpdateFeedRequest};

use crate::{
	host_logic::chat_rooms::{
		ChatFeedApply, ChatFeedApplyOutcome, ChatFeedRead, ChatFeedRoomSnapshot, ChatFeedWrite,
	},
	platform::{ChatFeedOutcome, ProductContext},
};

mod decision;

use decision::{ChatFeedDecision, chat_feed_decision, prepare_chat_feed_update};

/// The messages of the product rooms, as the core reads and writes them to
/// decide a feed update.
///
/// A host adapter over the host's own database implements it, and so can a
/// store that the core owns. The store keeps no transaction open between
/// the two calls, and it decides nothing: it reads, compares and writes.
#[async_trait::async_trait]
pub trait ChatFeedStorage: Send + Sync {
	/// Whether the store records accepted updates that leave messages unchanged.
	///
	/// Only stores that keep this history receive [`ChatFeedWrite::Nothing`]
	/// through [`Self::apply_chat_feed`]. Other stores need only the read.
	fn records_noop_updates(&self) -> bool {
		false
	}

	/// Read the room and the messages of `read`, among the rooms of `product`
	/// only.
	///
	/// A room that `product` takes part in as a bot, or does not have, reads
	/// as `None`. A message counts only when it belongs to that room. The store
	/// answers an error only for a failure of its own.
	async fn read_chat_feed(
		&self,
		product: &ProductContext,
		room_id: &str,
		read: ChatFeedRead,
	) -> Result<Option<ChatFeedRoomSnapshot>, GenericError>;

	/// Write `apply.write` if the room still reads as `apply.expected`.
	///
	/// In one write transaction the store reads `apply.read` again, as
	/// [`Self::read_chat_feed`] does, and compares the whole snapshot with
	/// `apply.expected`. When they differ, it writes nothing and answers
	/// `Changed` with what it read. When they are equal, it makes
	/// `apply.write` with the body of `apply.update`, commits, and answers
	/// `Committed`. It announces the change, for example to an open room
	/// screen, only after the commit.
	///
	/// An error means the store may or may not have committed: the core
	/// answers `HostFailure` and does not write again.
	async fn apply_chat_feed(
		&self,
		product: &ProductContext,
		room_id: &str,
		apply: ChatFeedApply,
	) -> Result<ChatFeedApplyOutcome, GenericError>;
}

/// How many times the core asks the store to write one feed update.
///
/// A `Changed` answer proves the store wrote nothing, so a second write is a
/// new decision, not a replay.
const APPLY_ATTEMPTS: usize = 2;

/// Decide and apply one feed update through `storage`.
///
/// The room's configuration comes from the snapshot, not from an earlier read,
/// so a write checks the configuration it was decided with. The outcome is
/// `Applied` or `Refused`; an error of the store, a snapshot that does not
/// answer its read, or a room that changed before every write is an error.
pub async fn update_feed_through_storage(
	storage: &dyn ChatFeedStorage,
	product: &ProductContext,
	request: HostChatUpdateFeedRequest,
) -> Result<ChatFeedOutcome, GenericError> {
	let HostChatUpdateFeedRequest { room_id, update } = request;
	let prepared = prepare_chat_feed_update(update);
	let mut snapshot = storage.read_chat_feed(product, &room_id, prepared.read().clone()).await?;
	let mut applies = 0;
	loop {
		let write = match chat_feed_decision(&prepared, snapshot.as_ref()) {
			Ok(ChatFeedDecision::Refuse { error }) => {
				return Ok(ChatFeedOutcome::Refused { error });
			},
			Ok(ChatFeedDecision::Apply { write: ChatFeedWrite::Nothing })
				if !storage.records_noop_updates() =>
			{
				return Ok(ChatFeedOutcome::Applied);
			},
			Ok(ChatFeedDecision::Apply { write }) => write,
			Err(_) => {
				return Err(GenericError {
					reason: format!(
						"the store read messages that room {room_id} was not asked for"
					),
				});
			},
		};
		if applies == APPLY_ATTEMPTS {
			return Err(GenericError {
				reason: format!("room {room_id} changed during each of {APPLY_ATTEMPTS} writes"),
			});
		}
		applies += 1;
		match storage
			.apply_chat_feed(product, &room_id, prepared.apply(snapshot, write))
			.await?
		{
			ChatFeedApplyOutcome::Committed => return Ok(ChatFeedOutcome::Applied),
			ChatFeedApplyOutcome::Changed { current } => snapshot = current,
		}
	}
}

#[cfg(all(test, feature = "mock"))]
mod tests;
