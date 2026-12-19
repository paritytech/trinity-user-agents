//! Row codecs and SQL operations shared by chat transactions.

use parity_scale_codec::{DecodeAll, Encode};
use rusqlite::{Connection, OptionalExtension, Row, params};
use truapi::latest::{
	ChatMessageBody, ChatMessageStatus, ChatRoomConfig, ChatRoomFooter, ImageSource,
};

use super::{ChatStoreError, MessageRow, RoomRow, import};
use crate::{
	ProductId,
	host_logic::{chat_rooms, chat_rooms::ChatMessageAuthor},
};

/// Room projection in the order expected by the row decoder.
pub const ROOM_COLUMNS: &str = r#"product_id, room_id, chat_key, name, icon, description,
	placeholder, footer, config, config_generation, preview, badge_kind, badge_count,
	created_at, updated_at, user_actions"#;

/// Message projection in the order expected by the row decoder.
pub const MESSAGE_COLUMNS: &str = r#"stored_id, chat_key, room_id, author, origin_participant_id,
	timestamp, body, body_kind, searchable_content, status, reply_to, edited_at, request,
	unread, order_seq, revision_body, revision_edited_at, reply_to_pending"#;

/// Read a room selected with `ROOM_COLUMNS`.
pub fn room_from_row(row: &Row<'_>) -> rusqlite::Result<RoomRow> {
	Ok(RoomRow {
		room_id: row.get(1)?,
		chat_key: row.get(2)?,
		name: row.get(3)?,
		icon: row.get(4)?,
		description: row.get(5)?,
		placeholder: row.get(6)?,
		footer: row.get(7)?,
		config: row.get(8)?,
		config_generation: to_u32(row.get::<_, i64>(9)?),
		preview: row.get(10)?,
		badge_kind: row.get(11)?,
		badge_count: row.get(12)?,
		created_at: to_u64(row.get::<_, i64>(13)?),
		updated_at: to_u64(row.get::<_, i64>(14)?),
		user_actions_owner: row.get(15)?,
	})
}

/// Read a message selected with `MESSAGE_COLUMNS`.
pub fn message_row_from(row: &Row<'_>) -> rusqlite::Result<MessageRow> {
	Ok(MessageRow {
		stored_id: row.get(0)?,
		chat_key: row.get(1)?,
		room_id: row.get(2)?,
		author: row.get(3)?,
		origin_participant_id: row.get(4)?,
		timestamp: to_u64(row.get::<_, i64>(5)?),
		body: row.get(6)?,
		status: row.get(9)?,
		reply_to: row.get(10)?,
		edited_at: row.get::<_, Option<i64>>(11)?.map(to_u64),
		request: row.get::<_, i64>(12)? != 0,
		unread: row.get::<_, i64>(13)? != 0,
		order_seq: row.get(14)?,
		revision_body: row.get(15)?,
		revision_edited_at: row.get::<_, Option<i64>>(16)?.map(to_u64),
		reply_to_pending: row.get(17)?,
	})
}

/// The room `room_id` of `product_id`, when the host stores its messages. The
/// user's messages, edits, reactions and seen marks of a room whose product
/// keeps its messages never reach the database: they go to the product
/// through its open screen.
pub fn host_stored_room(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
) -> Result<RoomRow, ChatStoreError> {
	let room = load_room(conn, product_id, room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
	if room_config(&room).product_source {
		return Err(ChatStoreError::ProductStoredRoom);
	}
	Ok(room)
}

/// Read the current declaration, if this product owns the room.
pub fn load_room(
	conn: &Connection,
	product_id: &ProductId,
	room_id: &str,
) -> Result<Option<RoomRow>, ChatStoreError> {
	if import::legacy_room_blocked(conn, product_id, room_id)? {
		return Ok(None);
	}
	const SQL: &str = const_format::concatcp!(
		r#"SELECT "#,
		ROOM_COLUMNS,
		r#"
		FROM chat_rooms
		WHERE product_id = ?1 AND room_id = ?2"#,
	);
	Ok(conn
		.query_row(SQL, params![product_id.as_str(), room_id], room_from_row)
		.optional()?)
}

/// Resolve a product message id within one room.
pub fn resolve_message_id(
	conn: &Connection,
	chat_key: &str,
	message_id: &str,
) -> Result<String, ChatStoreError> {
	let pushed_id = chat_rooms::chat_stored_message_id(chat_key, message_id);
	if message_in_room(conn, chat_key, &pushed_id)? {
		return Ok(pushed_id);
	}
	if chat_rooms::chat_product_message_id(chat_key, message_id) == message_id &&
		message_in_room(conn, chat_key, message_id)?
	{
		return Ok(message_id.to_owned());
	}
	Err(ChatStoreError::UnknownMessage)
}

/// Read a stored message by its namespaced id.
pub fn load_message_row(
	conn: &Connection,
	chat_key: &str,
	stored_id: &str,
) -> Result<Option<MessageRow>, ChatStoreError> {
	const SQL: &str = const_format::concatcp!(
		r#"SELECT "#,
		MESSAGE_COLUMNS,
		r#"
		FROM chat_messages
		WHERE chat_key = ?1 AND stored_id = ?2"#,
	);
	Ok(conn.query_row(SQL, params![chat_key, stored_id], message_row_from).optional()?)
}

/// Decode a declaration, including the defaults for a host-placed room.
pub fn room_config(room: &RoomRow) -> ChatRoomConfig {
	room.config
		.clone()
		.and_then(chat_rooms::decode_chat_room_config)
		.unwrap_or_default()
}

/// Decode the footer for a room projection.
pub fn room_footer(room: &RoomRow) -> ChatRoomFooter {
	room.footer
		.as_ref()
		.and_then(|bytes| ChatRoomFooter::decode_all(&mut bytes.as_slice()).ok())
		.unwrap_or(ChatRoomFooter::TextInput)
}

/// Decode the icon for a room projection.
pub fn room_icon(room: &RoomRow) -> Option<ImageSource> {
	room.icon
		.as_ref()
		.and_then(|bytes| ImageSource::decode_all(&mut bytes.as_slice()).ok())
}

/// Require the referenced message to belong to this room.
pub fn ensure_message_in_room(
	conn: &Connection,
	chat_key: &str,
	stored_id: &str,
) -> Result<(), ChatStoreError> {
	if message_in_room(conn, chat_key, stored_id)? {
		Ok(())
	} else {
		Err(ChatStoreError::UnknownMessage)
	}
}

/// Check that the stored id belongs to this room.
pub fn message_in_room(
	conn: &Connection,
	chat_key: &str,
	stored_id: &str,
) -> Result<bool, ChatStoreError> {
	let exists: i64 = conn.query_row(
		r#"SELECT EXISTS(
		       SELECT 1
		       FROM chat_messages
		       WHERE chat_key = ?1 AND stored_id = ?2
		   )"#,
		params![chat_key, stored_id],
		|row| row.get(0),
	)?;
	Ok(exists != 0)
}

/// Check whether the store already contains the message id.
pub fn message_exists(conn: &Connection, stored_id: &str) -> Result<bool, ChatStoreError> {
	let exists: i64 = conn.query_row(
		r#"SELECT EXISTS(
		       SELECT 1
		       FROM chat_messages
		       WHERE stored_id = ?1
		   )"#,
		params![stored_id],
		|row| row.get(0),
	)?;
	Ok(exists != 0)
}

/// Move the status of the message at `stored_id` to `status` when that moves
/// it forward. Answers whether it changed.
pub fn advance_status(
	conn: &Connection,
	stored_id: &str,
	status: ChatMessageStatus,
) -> Result<bool, ChatStoreError> {
	let current: Option<i64> = conn
		.query_row(
			r#"SELECT status
			   FROM chat_messages
			   WHERE stored_id = ?1"#,
			params![stored_id],
			|row| row.get(0),
		)
		.optional()?;
	let Some(current) = current else {
		return Ok(false);
	};
	if !chat_rooms::chat_status_advances(status_from_code(current)?, status) {
		return Ok(false);
	}
	conn.execute(
		r#"UPDATE chat_messages
		   SET status = ?1
		   WHERE stored_id = ?2"#,
		params![status_code(status), stored_id],
	)?;
	Ok(true)
}

/// Reserve the next message order in this transaction.
pub fn next_order(conn: &Connection) -> Result<i64, ChatStoreError> {
	let current: i64 = conn.query_row(
		r#"SELECT next_order
		   FROM chat_meta
		   WHERE id = 1"#,
		[],
		|row| row.get(0),
	)?;
	let next = current + 1;
	conn.execute(
		r#"UPDATE chat_meta
		   SET next_order = ?1
		   WHERE id = 1"#,
		params![next],
	)?;
	Ok(next)
}

/// Encode the body and derive its kind and searchable text.
pub fn encode_body_parts(body: &ChatMessageBody) -> (Vec<u8>, i64, String) {
	let kind = match body {
		ChatMessageBody::Text { .. } => 0,
		ChatMessageBody::RichText { .. } => 1,
		ChatMessageBody::Event(_) => 2,
		ChatMessageBody::Call(_) => 3,
		ChatMessageBody::Payment(_) => 4,
		ChatMessageBody::Custom { .. } => 5,
	};
	let searchable = match body {
		ChatMessageBody::Text { text } => text.clone(),
		ChatMessageBody::RichText { text, .. } => text.clone().unwrap_or_default(),
		ChatMessageBody::Custom { alt, .. } => alt.clone().unwrap_or_default(),
		ChatMessageBody::Event(_) | ChatMessageBody::Call(_) | ChatMessageBody::Payment(_) => {
			String::new()
		},
	};
	(body.encode(), kind, searchable)
}

/// Decode the stored SCALE body or report malformed data.
pub fn decode_body(bytes: &[u8]) -> Result<ChatMessageBody, ChatStoreError> {
	ChatMessageBody::decode_all(&mut &bytes[..]).map_err(|error| ChatStoreError::InvalidData {
		reason: format!("stored message body: {error}"),
	})
}

/// Encode a message author for SQLite.
pub fn author_code(author: ChatMessageAuthor) -> i64 {
	match author {
		ChatMessageAuthor::User => 0,
		ChatMessageAuthor::Product => 1,
		ChatMessageAuthor::Other => 2,
	}
}

/// Decode a stored author, rejecting unknown codes.
pub fn author_from_code(code: i64) -> Result<ChatMessageAuthor, ChatStoreError> {
	match code {
		0 => Ok(ChatMessageAuthor::User),
		1 => Ok(ChatMessageAuthor::Product),
		2 => Ok(ChatMessageAuthor::Other),
		other => {
			Err(ChatStoreError::InvalidData { reason: format!("unknown message author {other}") })
		},
	}
}

/// Encode a message status for SQLite.
pub fn status_code(status: ChatMessageStatus) -> i64 {
	match status {
		ChatMessageStatus::Preparing => 0,
		ChatMessageStatus::Sent => 1,
		ChatMessageStatus::Delivered => 2,
		ChatMessageStatus::Read => 3,
		ChatMessageStatus::Failed => 4,
	}
}

/// Decode a stored status, rejecting unknown codes.
pub fn status_from_code(code: i64) -> Result<ChatMessageStatus, ChatStoreError> {
	match code {
		0 => Ok(ChatMessageStatus::Preparing),
		1 => Ok(ChatMessageStatus::Sent),
		2 => Ok(ChatMessageStatus::Delivered),
		3 => Ok(ChatMessageStatus::Read),
		4 => Ok(ChatMessageStatus::Failed),
		other => {
			Err(ChatStoreError::InvalidData { reason: format!("unknown message status {other}") })
		},
	}
}

/// Namespace a room id by the product that owns it.
pub fn product_chat_key(product_id: &ProductId, room_id: &str) -> String {
	format!(
		"product:{}:{}:{}:{room_id}",
		product_id.as_str().len(),
		product_id.as_str(),
		room_id.len()
	)
}

/// Make a fresh id for a message created by the host.
pub fn new_message_id() -> String {
	format!("message-{}", nanoid::nanoid!())
}

/// Bound a collection length to a native count.
pub fn count_u32(value: usize) -> u32 {
	u32::try_from(value).unwrap_or(u32::MAX)
}

/// Bound an unsigned value to the SQLite integer range.
pub fn to_i64(value: u64) -> i64 {
	i64::try_from(value).unwrap_or(i64::MAX)
}

/// Convert a stored counter to its unsigned representation.
pub fn to_u64(value: i64) -> u64 {
	u64::try_from(value).unwrap_or_default()
}

/// Bound a stored value to the native counter range.
pub fn to_u32(value: i64) -> u32 {
	u32::try_from(value.max(0)).unwrap_or(u32::MAX)
}
