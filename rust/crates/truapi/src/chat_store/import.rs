//! Import of legacy rooms and the ownership records that prevent a second import.

use std::collections::BTreeSet;

use parity_scale_codec::Encode;
use rusqlite::{Connection, OptionalExtension, params};
use truapi::latest::{ChatMessageBody, ChatRoomFooter};

use super::{
	ChatImportOutcome, ChatStoreError, ImportedChatMessage, ImportedProductRoom,
	LegacyRoomOwnership, SqliteChatStore, dao, database,
};
use crate::{ProductId, host_logic::chat_rooms, unix_time};

impl SqliteChatStore {
	/// Import one existing native product room in one write transaction.
	pub async fn import_product_room(
		&self,
		room: ImportedProductRoom,
	) -> Result<ChatImportOutcome, ChatStoreError> {
		let imported = self.write(move |conn| import_room_in(conn, room)).await?;
		if imported {
			Ok(ChatImportOutcome::Imported)
		} else {
			Ok(ChatImportOutcome::AlreadyImported)
		}
	}

	/// Which storage owns a legacy native product room.
	pub async fn legacy_room_ownership(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<LegacyRoomOwnership, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.read(move |conn| {
			let imported: i64 =
				conn.query_row(ROOM_IMPORTED, params![product.as_str(), room_id], |row| {
					row.get(0)
				})?;
			if imported != 0 || dao::load_room(conn, &product, &room_id)?.is_some() {
				return Ok(LegacyRoomOwnership::Imported);
			}
			match legacy_room_block_retryable(conn, &product, &room_id)? {
				Some(true) => Ok(LegacyRoomOwnership::Pending),
				Some(false) => Ok(LegacyRoomOwnership::Blocked),
				None => Ok(LegacyRoomOwnership::Unknown),
			}
		})
		.await
	}

	/// Keep a failed legacy room native. The store never creates a Rust copy
	/// of a blocked room and never imports it again.
	pub async fn block_legacy_room(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<(), ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.write(move |conn| {
			if legacy_room_imported_or_active(conn, &product, &room_id)? {
				return Ok(());
			}
			let existing = legacy_room_block_retryable(conn, &product, &room_id)?;
			let changed = match existing {
				Some(false) => false,
				Some(true) => {
					conn.execute(
						r#"UPDATE chat_legacy_room_blocks
						   SET retryable = 0, blocked_at = ?3
						   WHERE product_id = ?1 AND room_id = ?2"#,
						params![
							product.as_str(),
							room_id,
							dao::to_i64(unix_time::current_unix_millis())
						],
					)?;
					true
				},
				None => {
					conn.execute(
						r#"INSERT INTO chat_legacy_room_blocks (product_id, room_id, blocked_at, retryable)
						   VALUES (?1, ?2, ?3, 0)"#,
						params![
							product.as_str(),
							room_id,
							dao::to_i64(unix_time::current_unix_millis())
						],
					)?;
					true
				},
			};
			if changed {
				database::bump_revision(conn)?;
			}
			Ok(())
		})
		.await
	}

	/// Mark a legacy room with a transient import failure as pending retry.
	/// Native storage keeps ownership; a later import may still store it.
	pub async fn mark_legacy_room_pending(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<(), ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.write(move |conn| {
			if legacy_room_imported_or_active(conn, &product, &room_id)? ||
				legacy_room_block_retryable(conn, &product, &room_id)?.is_some()
			{
				return Ok(());
			}
			conn.execute(
				r#"INSERT INTO chat_legacy_room_blocks (product_id, room_id, blocked_at, retryable)
				   VALUES (?1, ?2, ?3, 1)"#,
				params![product.as_str(), room_id, dao::to_i64(unix_time::current_unix_millis())],
			)?;
			database::bump_revision(conn)?;
			Ok(())
		})
		.await
	}
}

/// Check whether legacy data prevents the host from taking this room.
pub fn legacy_room_blocked(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
) -> Result<bool, ChatStoreError> {
	Ok(legacy_room_block_retryable(conn, product_id, room_id)?.is_some())
}

fn legacy_room_block_retryable(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
) -> Result<Option<bool>, ChatStoreError> {
	let retryable: Option<i64> = conn
		.query_row(
			r#"SELECT retryable
			   FROM chat_legacy_room_blocks
			   WHERE product_id = ?1 AND room_id = ?2"#,
			params![product_id.as_str(), room_id],
			|row| row.get(0),
		)
		.optional()?;
	Ok(retryable.map(|value| value != 0))
}

const ROOM_IMPORTED: &str = r#"
	SELECT EXISTS(
		SELECT 1
		FROM chat_imported_rooms
		WHERE product_id = ?1 AND room_id = ?2
	)
"#;

fn legacy_room_imported_or_active(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
) -> Result<bool, ChatStoreError> {
	const SQL: &str = const_format::concatcp!(
		ROOM_IMPORTED,
		r#"OR EXISTS(
			SELECT 1
			FROM chat_rooms
			WHERE product_id = ?1 AND room_id = ?2
		)"#,
	);
	let imported_or_active: i64 =
		conn.query_row(SQL, params![product_id.as_str(), room_id], |row| row.get(0))?;
	Ok(imported_or_active != 0)
}

/// Import one native product room inside the caller's write transaction.
/// Answers whether this call stored the room; `false` means the room was
/// imported before and nothing changed.
fn import_room_in(conn: &Connection, room: ImportedProductRoom) -> Result<bool, ChatStoreError> {
	let ImportedProductRoom { product_id, room_id, name, icon, mut footer, created_at, messages } =
		room;
	if room_id.is_empty() {
		return Err(ChatStoreError::InvalidData { reason: "room id must not be empty".into() });
	}
	if name.is_empty() {
		return Err(ChatStoreError::InvalidData { reason: "room name must not be empty".into() });
	}
	let already_imported: i64 =
		conn.query_row(ROOM_IMPORTED, params![product_id.as_str(), room_id], |row| row.get(0))?;
	if already_imported != 0 {
		return Ok(false);
	}
	if matches!(legacy_room_block_retryable(conn, &product_id, &room_id)?, Some(false)) {
		return Ok(false);
	}
	if dao::load_room(conn, &product_id, &room_id)?.is_some() {
		return Err(ChatStoreError::ImportConflict {
			reason: format!("room {room_id} already exists in the store and was not imported"),
		});
	}

	if let ChatRoomFooter::Card(card) = &mut footer {
		card.message_type =
			crate::platform::validate_chat_custom_type(&card.message_type, &card.payload)
				.map_err(|error| ChatStoreError::InvalidData { reason: error.to_string() })?;
	}
	let chat_key = dao::product_chat_key(&product_id, &room_id);
	let importable = |body: &ChatMessageBody| {
		matches!(body, ChatMessageBody::Text { .. } | ChatMessageBody::Custom { .. })
	};
	let mut message_ids = BTreeSet::new();
	for message in &messages {
		if message.message_id.is_empty() {
			return Err(ChatStoreError::InvalidData {
				reason: "message id must not be empty".into(),
			});
		}
		if message.origin_participant_id.is_empty() {
			return Err(ChatStoreError::InvalidData {
				reason: format!("message {} has no origin participant", message.message_id),
			});
		}
		if chat_rooms::chat_product_message_id(&chat_key, &message.message_id) != message.message_id
		{
			return Err(ChatStoreError::InvalidData {
				reason: format!(
					"message id {} starts with its room's stored id prefix and would change on the wire",
					message.message_id
				),
			});
		}
		if !message_ids.insert(message.message_id.as_str()) {
			return Err(ChatStoreError::ImportConflict {
				reason: format!("message id {} appears twice in the room", message.message_id),
			});
		}
		if dao::message_exists(conn, &message.message_id)? {
			return Err(ChatStoreError::ImportConflict {
				reason: format!("message id {} is already stored", message.message_id),
			});
		}
		if !importable(&message.body) {
			return Err(ChatStoreError::InvalidData {
				reason: format!(
					"message {} has a body kind the store does not import",
					message.message_id
				),
			});
		}
		if let Some(revision) = &message.revision {
			let Some(edited_at) = message.edited_at else {
				return Err(ChatStoreError::InvalidData {
					reason: format!(
						"message {} has an earlier revision but no edit mark",
						message.message_id
					),
				});
			};
			if !importable(&revision.body) {
				return Err(ChatStoreError::InvalidData {
					reason: format!(
						"message {} has a revision body kind the store does not import",
						message.message_id
					),
				});
			}
			if revision
				.edited_at
				.is_some_and(|revision_edited_at| revision_edited_at > edited_at)
			{
				return Err(ChatStoreError::InvalidData {
					reason: format!(
						"message {} has a revision edited after its last edit",
						message.message_id
					),
				});
			}
		}
		let mut reactions = BTreeSet::new();
		for reaction in &message.reactions {
			if reaction.participant_id.is_empty() || reaction.emoji.is_empty() {
				return Err(ChatStoreError::InvalidData {
					reason: format!("message {} has an empty reaction", message.message_id),
				});
			}
			if !reactions.insert((reaction.participant_id.as_str(), reaction.emoji.as_str())) {
				return Err(ChatStoreError::InvalidData {
					reason: format!(
						"message {} has the same reaction of one participant twice",
						message.message_id
					),
				});
			}
		}
	}
	for message in &messages {
		if let Some(reply_to) = &message.reply_to &&
			!message_ids.contains(reply_to.as_str())
		{
			return Err(ChatStoreError::InvalidData {
				reason: format!(
					"message {} replies to a message outside the room: {reply_to}",
					message.message_id
				),
			});
		}
	}

	let mut ordered: Vec<&ImportedChatMessage> = messages.iter().collect();
	ordered.sort_by_key(|message| (message.order, message.timestamp, message.message_id.as_str()));

	let now = dao::to_i64(unix_time::current_unix_millis());
	let created_at = dao::to_i64(created_at);
	let icon_bytes = icon.as_ref().map(Encode::encode);
	let footer_bytes = match footer {
		ChatRoomFooter::TextInput => None,
		footer => Some(footer.encode()),
	};
	conn.execute(
		r#"INSERT INTO chat_rooms (
		       product_id, room_id, chat_key, name, icon, description, placeholder,
		       footer, config, config_generation, preview, badge_kind, badge_count,
		       created_at, updated_at
		   )
		   VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, ?6, NULL, 0, NULL, 0, 0, ?7, ?7)"#,
		params![product_id.as_str(), room_id, chat_key, name, icon_bytes, footer_bytes, created_at],
	)?;
	for message in ordered {
		let (body_bytes, body_kind, searchable) = dao::encode_body_parts(&message.body);
		let order = dao::next_order(conn)?;
		let revision_body = message.revision.as_ref().map(|revision| revision.body.encode());
		let revision_edited_at = message
			.revision
			.as_ref()
			.and_then(|revision| revision.edited_at)
			.map(dao::to_i64);
		conn.execute(
			r#"INSERT INTO chat_messages (
			       stored_id, chat_key, room_id, author, origin_participant_id, timestamp,
			       body, body_kind, searchable_content, status, reply_to, edited_at,
			       request, unread, order_seq, revision_body, revision_edited_at
			   )
			   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0, ?13, ?14, ?15, ?16)"#,
			params![
				message.message_id,
				chat_key,
				room_id,
				dao::author_code(message.author),
				message.origin_participant_id,
				dao::to_i64(message.timestamp),
				body_bytes,
				body_kind,
				searchable,
				dao::status_code(message.status),
				message.reply_to,
				message.edited_at.map(dao::to_i64),
				i64::from(message.unread),
				order,
				revision_body,
				revision_edited_at,
			],
		)?;
		for reaction in &message.reactions {
			let seen = i64::from(reaction.seen || reaction.participant_id == "user");
			conn.execute(
				r#"INSERT INTO chat_message_reactions (stored_id, participant_id, emoji, seen)
				   VALUES (?1, ?2, ?3, ?4)"#,
				params![message.message_id, reaction.participant_id, reaction.emoji, seen],
			)?;
		}
	}
	conn.execute(
		r#"INSERT INTO chat_imported_rooms (product_id, room_id, imported_at)
		   VALUES (?1, ?2, ?3)"#,
		params![product_id.as_str(), room_id, now],
	)?;
	conn.execute(
		r#"DELETE FROM chat_legacy_room_blocks
		   WHERE product_id = ?1 AND room_id = ?2 AND retryable = 1"#,
		params![product_id.as_str(), room_id],
	)?;
	database::bump_revision(conn)?;
	Ok(true)
}
