//! Feed decisions and writes in one transaction.

use rusqlite::{Connection, OptionalExtension, params};
use truapi::latest::{
	ChatFeedUpdate, ChatMessage, GenericError, HostChatUpdateFeedError, HostChatUpdateFeedRequest,
};

use super::{
	ChatStoreError, OutboxSender, ProductRoomKey, RoomRow, SqliteChatStore, dao, database, error,
	outbox,
};
use crate::{
	ProductId,
	host_internal::chat_store::{PreparedChatFeedUpdateExt, UserActionStore},
	host_logic::chat_rooms::{
		self, ChatFeedDecision, ChatFeedMatches, ChatFeedRead, ChatFeedRoomSnapshot, ChatFeedWrite,
		ChatMessageAuthor, ChatStoredMessage,
	},
	platform::{ChatFeedOutcome, ProductContext},
};

impl SqliteChatStore {
	/// Decide and apply one feed update in one write transaction.
	pub async fn update_feed_atomic(
		&self,
		product: &ProductContext,
		request: HostChatUpdateFeedRequest,
	) -> Result<ChatFeedOutcome, GenericError> {
		let product_id = product.product_id.clone();
		let HostChatUpdateFeedRequest { room_id, update } = request;
		let sender = OutboxSender::capture(self);
		let rooms = self.product_rooms();
		let declaration = self.product_declaration(&product_id, &room_id);
		let order = self.user_action_order.lock_arc().await;
		if declaration.is_cancelled() || rooms.ended() {
			return Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownRoom });
		}
		let key = ProductRoomKey { product_id: product_id.clone(), room_id: room_id.clone() };
		let store = self.clone();
		database::complete_write(async move {
			let _order = order;
			let write = move |conn: &Connection| {
				let prepared = chat_rooms::prepare_chat_feed_update(update);
				let snapshot = read_feed_snapshot(conn, &product_id, &room_id, prepared.read())?;
				// The product keeps the messages of this room: the update goes
				// to its open screens, never to the database.
				let mut product_kept = snapshot
					.as_ref()
					.is_some_and(|room| !room.persist)
					.then(|| prepared.update().clone());
				let outcome = match chat_rooms::chat_feed_decision(&prepared, snapshot.as_ref()) {
					Err(_) => {
						return Err(ChatStoreError::InvalidData {
							reason: format!(
								"the store read messages that room {room_id} was not asked for"
							),
						});
					},
					Ok(ChatFeedDecision::Refuse { error }) => ChatFeedOutcome::Refused { error },
					Ok(ChatFeedDecision::Apply { write: ChatFeedWrite::Nothing }) => {
						ChatFeedOutcome::Applied
					},
					Ok(ChatFeedDecision::Apply { write }) => {
						let room = dao::load_room(conn, &product_id, &room_id)?
							.ok_or(ChatStoreError::UnknownRoom)?;
						apply_feed_write(conn, &room, write, prepared.update())?;
						database::bump_revision(conn)?;
						ChatFeedOutcome::Applied
					},
				};
				if matches!(outcome, ChatFeedOutcome::Applied) &&
					matches!(prepared.update(), ChatFeedUpdate::StatusChanged { .. }) &&
					let Some(room) = dao::load_room(conn, &product_id, &room_id)? &&
					let Some(created) = outbox::receipt(conn, &room, &sender, prepared.update())?
				{
					product_kept = Some(created);
				}
				Ok((outcome, product_kept))
			};
			let (outcome, product_kept) = store.write(write).await?;
			if let (ChatFeedOutcome::Applied, Some(update)) = (&outcome, product_kept) {
				rooms.publish_feed(&key, update);
			}
			Ok(outcome)
		})
		.await
		.map_err(error::store_error)
	}
}

fn read_feed_snapshot(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
	read: &ChatFeedRead,
) -> Result<Option<ChatFeedRoomSnapshot>, ChatStoreError> {
	let Some(room) = dao::load_room(conn, product_id, room_id)? else {
		return Ok(None);
	};
	let chat_key = room.chat_key.as_str();
	let matches = |id: &str| -> Result<ChatFeedMatches, ChatStoreError> {
		Ok(ChatFeedMatches {
			pushed: stored_message_at(
				conn,
				chat_key,
				&chat_rooms::chat_stored_message_id(chat_key, id),
			)?,
			bare: if chat_rooms::chat_product_message_id(chat_key, id) == id {
				stored_message_at(conn, chat_key, id)?
			} else {
				None
			},
		})
	};
	let persist = !dao::room_config(&room).product_source;
	Ok(Some(ChatFeedRoomSnapshot {
		chat_key: chat_key.to_owned(),
		persist,
		target: matches(&read.message_id)?,
		reply_to: read.reply_to.as_deref().map(matches).transpose()?.unwrap_or_default(),
	}))
}

fn stored_message_at(
	conn: &Connection,
	chat_key: &str,
	stored_id: &str,
) -> Result<Option<ChatStoredMessage>, ChatStoreError> {
	let author: Option<i64> = conn
		.query_row(
			r#"SELECT author
			   FROM chat_messages
			   WHERE chat_key = ?1 AND stored_id = ?2"#,
			params![chat_key, stored_id],
			|row| row.get(0),
		)
		.optional()?;
	author
		.map(|author| {
			Ok(ChatStoredMessage {
				stored_id: stored_id.to_owned(),
				author: dao::author_from_code(author)?,
			})
		})
		.transpose()
}

/// Replace a message body while retaining its previous revision.
pub const EDIT_MESSAGE: &str = r#"
	UPDATE chat_messages
	SET revision_body = ?1, revision_edited_at = ?2, body = ?3, body_kind = ?4,
	    searchable_content = ?5, edited_at = ?6
	WHERE chat_key = ?7 AND stored_id = ?8
"#;

fn apply_feed_write(
	conn: &Connection,
	room: &RoomRow,
	write: ChatFeedWrite,
	update: &ChatFeedUpdate,
) -> Result<(), ChatStoreError> {
	match write {
		ChatFeedWrite::Insert { stored_id, reply_to } => {
			let ChatFeedUpdate::New(message) = update else {
				return Err(ChatStoreError::InvalidData {
					reason: "an insert needs a new message update".into(),
				});
			};
			let reply_to_pending = pending_quote(reply_to.as_deref(), message);
			let (body_bytes, body_kind, searchable) = dao::encode_body_parts(&message.body);
			let order = dao::next_order(conn)?;
			conn.execute(
				const_format::concatcp!(
					r#"INSERT INTO chat_messages ("#,
					dao::MESSAGE_COLUMNS,
					r#")
					VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 1,
						?14, NULL, NULL, ?15)"#,
				),
				params![
					stored_id,
					room.chat_key,
					room.room_id,
					dao::author_code(ChatMessageAuthor::Product),
					message.origin.participant_id,
					dao::to_i64(message.timestamp),
					body_bytes,
					body_kind,
					searchable,
					dao::status_code(message.status),
					reply_to,
					message.edited_at.map(dao::to_i64),
					i64::from(message.request),
					order,
					reply_to_pending,
				],
			)?;
			conn.execute(
				r#"
					UPDATE chat_messages
					SET reply_to = ?1, reply_to_pending = NULL
					WHERE chat_key = ?2 AND reply_to_pending = ?3
				"#,
				params![stored_id, room.chat_key, message.message_id],
			)?;
			Ok(())
		},
		ChatFeedWrite::Edit { stored_id, edited_at } => {
			let ChatFeedUpdate::Edited { body, .. } = update else {
				return Err(ChatStoreError::InvalidData {
					reason: "an edit needs an edited update".into(),
				});
			};
			let current = dao::load_message_row(conn, &room.chat_key, &stored_id)?
				.ok_or(ChatStoreError::UnknownMessage)?;
			let (body_bytes, body_kind, searchable) = dao::encode_body_parts(body);
			let updated = conn.execute(
				EDIT_MESSAGE,
				params![
					current.body,
					current.edited_at.map(dao::to_i64),
					body_bytes,
					body_kind,
					searchable,
					dao::to_i64(edited_at),
					room.chat_key,
					stored_id,
				],
			)?;
			if updated == 0 {
				return Err(ChatStoreError::UnknownMessage);
			}
			Ok(())
		},
		ChatFeedWrite::Replace { stored_id, reply_to } => {
			let ChatFeedUpdate::Replaced(message) = update else {
				return Err(ChatStoreError::InvalidData {
					reason: "a replace needs a replaced update".into(),
				});
			};
			let reply_to_pending = pending_quote(reply_to.as_deref(), message);
			let (body_bytes, body_kind, searchable) = dao::encode_body_parts(&message.body);
			let updated = conn.execute(
				r#"UPDATE chat_messages
				   SET body = ?1, body_kind = ?2, searchable_content = ?3,
				       reply_to = ?4, reply_to_pending = ?5
				   WHERE chat_key = ?6 AND stored_id = ?7"#,
				params![
					body_bytes,
					body_kind,
					searchable,
					reply_to,
					reply_to_pending,
					room.chat_key,
					stored_id,
				],
			)?;
			if updated == 0 {
				return Err(ChatStoreError::UnknownMessage);
			}
			Ok(())
		},
		ChatFeedWrite::PlaceReaction { stored_id, participant_id, emoji } => {
			dao::ensure_message_in_room(conn, &room.chat_key, &stored_id)?;
			let seen = if participant_id == "user" { 1 } else { 0 };
			conn.execute(
				r#"INSERT OR IGNORE INTO chat_message_reactions (stored_id, participant_id, emoji, seen)
				   VALUES (?1, ?2, ?3, ?4)"#,
				params![stored_id, participant_id, emoji, seen],
			)?;
			Ok(())
		},
		ChatFeedWrite::RemoveReaction { stored_id, participant_id, emoji } => {
			dao::ensure_message_in_room(conn, &room.chat_key, &stored_id)?;
			conn.execute(
				r#"DELETE FROM chat_message_reactions
				   WHERE stored_id = ?1 AND participant_id = ?2 AND emoji = ?3"#,
				params![stored_id, participant_id, emoji],
			)?;
			Ok(())
		},
		ChatFeedWrite::SetStatus { stored_id, status } => {
			dao::ensure_message_in_room(conn, &room.chat_key, &stored_id)?;
			dao::advance_status(conn, &stored_id, status)?;
			Ok(())
		},
		ChatFeedWrite::Delete { stored_id } => {
			let deleted = conn.execute(
				r#"DELETE FROM chat_messages
				   WHERE chat_key = ?1 AND stored_id = ?2"#,
				params![room.chat_key, stored_id],
			)?;
			if deleted == 0 {
				return Err(ChatStoreError::UnknownMessage);
			}
			Ok(())
		},
		ChatFeedWrite::Nothing => Ok(()),
	}
}

/// The product's id of the message `message` quotes while the room does not
/// hold it yet: the room keeps it until that message arrives.
fn pending_quote(reply_to: Option<&str>, message: &ChatMessage) -> Option<String> {
	match (reply_to, &message.reply) {
		(None, Some(reply)) => Some(reply.message_id.clone()),
		_ => None,
	}
}
