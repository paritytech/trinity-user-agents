//! Messages, edits, reactions and read markers in host-stored rooms.

use rusqlite::params;
use truapi::latest::{ChatMessageBody, ChatMessageStatus};

use super::{
	ChatStoreError, NativeChatMessage, NativeChatSeenOutcome, SqliteChatStore, dao, database, feed,
	queries,
};
use crate::{
	ProductId,
	host_logic::{chat_rooms, chat_rooms::ChatMessageAuthor},
	unix_time,
};

impl SqliteChatStore {
	/// Edit a message the user wrote in a host-stored product room.
	pub async fn edit_user_message(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_id: &str,
		body: ChatMessageBody,
		edited_at: Option<u64>,
	) -> Result<NativeChatMessage, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let message_id = message_id.to_owned();
		self.write(move |conn| {
			let room =
				dao::load_room(conn, &product, &room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
			let stored_id = dao::resolve_message_id(conn, &room.chat_key, &message_id)?;
			let current = dao::load_message_row(conn, &room.chat_key, &stored_id)?
				.ok_or(ChatStoreError::UnknownMessage)?;
			if dao::author_from_code(current.author)? != ChatMessageAuthor::User {
				return Err(ChatStoreError::InvalidData {
					reason: "only the user's message can be edited".into(),
				});
			}
			if !matches!(body, ChatMessageBody::Text { .. } | ChatMessageBody::RichText { .. }) {
				return Err(ChatStoreError::InvalidData {
					reason: "only text messages can be edited".into(),
				});
			}
			let (body_bytes, body_kind, searchable) = dao::encode_body_parts(&body);
			let edited_at = edited_at.unwrap_or_else(unix_time::current_unix_millis);
			conn.execute(
				feed::EDIT_MESSAGE,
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
			database::bump_revision(conn)?;
			let row = dao::load_message_row(conn, &room.chat_key, &stored_id)?
				.ok_or(ChatStoreError::UnknownMessage)?;
			queries::native_message_from_row(conn, &row)
		})
		.await
	}

	/// Place the user's reaction on a message of a host-stored product room.
	pub async fn place_user_reaction(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_id: &str,
		emoji: &str,
	) -> Result<(), ChatStoreError> {
		if emoji.is_empty() {
			return Err(ChatStoreError::InvalidData { reason: "emoji must not be empty".into() });
		}
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let message_id = message_id.to_owned();
		let emoji = emoji.to_owned();
		self.write(move |conn| {
			let room =
				dao::load_room(conn, &product, &room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
			let stored_id = dao::resolve_message_id(conn, &room.chat_key, &message_id)?;
			let inserted = conn.execute(
				r#"INSERT OR IGNORE INTO chat_message_reactions (stored_id, participant_id, emoji, seen)
				   VALUES (?1, 'user', ?2, 1)"#,
				params![stored_id, emoji],
			)?;
			if inserted > 0 {
				database::bump_revision(conn)?;
			}
			Ok(())
		})
		.await
	}

	/// Remove the user's reaction from a message of a host-stored product room.
	pub async fn remove_user_reaction(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_id: &str,
		emoji: &str,
	) -> Result<(), ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let message_id = message_id.to_owned();
		let emoji = emoji.to_owned();
		self.write(move |conn| {
			let room =
				dao::load_room(conn, &product, &room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
			let stored_id = dao::resolve_message_id(conn, &room.chat_key, &message_id)?;
			let deleted = conn.execute(
				r#"DELETE FROM chat_message_reactions
				   WHERE stored_id = ?1 AND participant_id = 'user' AND emoji = ?2"#,
				params![stored_id, emoji],
			)?;
			if deleted > 0 {
				database::bump_revision(conn)?;
			}
			Ok(())
		})
		.await
	}

	/// Store a message the user wrote.
	pub async fn append_user_message(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_id: Option<String>,
		body: ChatMessageBody,
		reply_to: Option<String>,
		timestamp: Option<u64>,
	) -> Result<NativeChatMessage, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.write(move |conn| {
			let room =
				dao::load_room(conn, &product, &room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
			let stored_id = match message_id {
				Some(id) if !id.is_empty() => id,
				Some(_) => {
					return Err(ChatStoreError::InvalidData {
						reason: "message id must not be empty".into(),
					});
				},
				None => dao::new_message_id(),
			};
			if chat_rooms::chat_product_message_id(&room.chat_key, &stored_id) != stored_id ||
				dao::message_exists(conn, &stored_id)? ||
				dao::message_in_room(
					conn,
					&room.chat_key,
					&chat_rooms::chat_stored_message_id(&room.chat_key, &stored_id),
				)? {
				return Err(ChatStoreError::InvalidData {
					reason: format!("message id already stored: {stored_id}"),
				});
			}
			if let Some(reply_to) = &reply_to &&
				!dao::message_in_room(conn, &room.chat_key, reply_to)?
			{
				return Err(ChatStoreError::UnknownMessage);
			}
			let (body_bytes, body_kind, searchable) = dao::encode_body_parts(&body);
			let order = dao::next_order(conn)?;
			let timestamp = timestamp.unwrap_or_else(unix_time::current_unix_millis);
			conn.execute(
				r#"INSERT INTO chat_messages (
				       stored_id, chat_key, room_id, author, origin_participant_id, timestamp,
				       body, body_kind, searchable_content, status, reply_to, edited_at,
				       request, unread, order_seq, revision_body, revision_edited_at
				   )
				   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, NULL, 0, 0, ?12, NULL, NULL)"#,
				params![
					stored_id,
					room.chat_key,
					room.room_id,
					dao::author_code(ChatMessageAuthor::User),
					"user",
					dao::to_i64(timestamp),
					body_bytes,
					body_kind,
					searchable,
					dao::status_code(ChatMessageStatus::Sent),
					reply_to,
					order,
				],
			)?;
			database::bump_revision(conn)?;
			let row = dao::load_message_row(conn, &room.chat_key, &stored_id)?
				.ok_or(ChatStoreError::UnknownMessage)?;
			queries::native_message_from_row(conn, &row)
		})
		.await
	}

	/// Mark messages up to `through_order`, or all messages, seen.
	pub async fn mark_room_seen(
		&self,
		product_id: &ProductId,
		room_id: &str,
		through_order: Option<i64>,
	) -> Result<NativeChatSeenOutcome, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.write(move |conn| {
			let room =
				dao::load_room(conn, &product, &room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
			let messages = conn.execute(
				r#"UPDATE chat_messages
				   SET unread = 0
				   WHERE chat_key = ?1 AND unread = 1 AND (?2 IS NULL OR order_seq <= ?2)"#,
				params![room.chat_key, through_order],
			)?;
			let reactions = conn.execute(
				r#"UPDATE chat_message_reactions
				   SET seen = 1
				   WHERE seen = 0 AND stored_id IN (
				       SELECT stored_id
				       FROM chat_messages
				       WHERE chat_key = ?1 AND (?2 IS NULL OR order_seq <= ?2)
				   )"#,
				params![room.chat_key, through_order],
			)?;
			let revision = if messages > 0 || reactions > 0 {
				database::bump_revision(conn)?
			} else {
				database::commit_revision_in(conn)?
			};
			Ok(NativeChatSeenOutcome {
				messages: dao::count_u32(messages),
				reactions: dao::count_u32(reactions),
				commit_revision: revision,
			})
		})
		.await
	}
}

/// Mark only the indicated messages and reactions seen, by product-visible
/// id.
pub async fn mark_messages_seen(
	store: &SqliteChatStore,
	product_id: &ProductId,
	room_id: &str,
	message_ids: Vec<String>,
	reaction_message_ids: Vec<String>,
) -> Result<NativeChatSeenOutcome, ChatStoreError> {
	let product = product_id.clone();
	let room_id = room_id.to_owned();
	store
		.write(move |conn| {
			let room =
				dao::load_room(conn, &product, &room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
			let mark = |ids: Vec<String>, sql: &str| -> Result<u32, ChatStoreError> {
				let mut statement = conn.prepare(sql)?;
				let mut count = 0;
				for id in ids {
					match dao::resolve_message_id(conn, &room.chat_key, &id) {
						Ok(stored_id) => count += statement.execute([stored_id])?,
						Err(ChatStoreError::UnknownMessage) => continue,
						Err(error) => return Err(error),
					}
				}
				Ok(dao::count_u32(count))
			};
			let messages = mark(
				message_ids,
				r#"UPDATE chat_messages
				   SET unread = 0
				   WHERE stored_id = ?1 AND unread = 1"#,
			)?;
			let reactions = mark(
				reaction_message_ids,
				r#"UPDATE chat_message_reactions
				   SET seen = 1
				   WHERE stored_id = ?1 AND seen = 0"#,
			)?;
			let commit_revision = if messages > 0 || reactions > 0 {
				database::bump_revision(conn)?
			} else {
				database::commit_revision_in(conn)?
			};
			Ok(NativeChatSeenOutcome { messages, reactions, commit_revision })
		})
		.await
}
