//! Room, message and badge projections for native readers.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use truapi::latest::{ChatMessageOrigin, ChatPreviewMessage, ChatReactionSummary};

use super::{
	ChatBadgeProjection, ChatRoomBadgeProjection, ChatStoreError, MessageRow, NativeChatBadgeKind,
	NativeChatMessage, NativeChatRevision, NativeChatRoom, RoomRow, SqliteChatStore, dao,
	dao::MESSAGE_COLUMNS,
};
use crate::{
	ProductId,
	host_logic::{chat_rooms, chat_rooms::ChatMessageAuthor},
};

impl SqliteChatStore {
	/// Badge projection of this store's rooms.
	pub async fn badge_projection(&self) -> Result<ChatBadgeProjection, ChatStoreError> {
		self.read(query_badge_projection).await
	}

	/// Rooms of `product_id`, ordered by room id.
	pub async fn list_rooms(
		&self,
		product_id: &ProductId,
	) -> Result<Vec<NativeChatRoom>, ChatStoreError> {
		let product = product_id.clone();
		self.read(move |conn| {
			let mut stmt = conn.prepare(
				"SELECT product_id, room_id, chat_key, name, icon, description, placeholder, footer, config, config_generation, preview, badge_kind, badge_count, created_at, updated_at FROM chat_rooms WHERE product_id = ?1 ORDER BY room_id",
			)?;
			let rooms = stmt
				.query_map(params![product.as_str()], dao::room_from_row)?
				.collect::<Result<Vec<_>, _>>()?;
			rooms
				.iter()
				.map(|room| room_summary(conn, &product, room))
				.collect()
		})
		.await
	}

	/// One room of `product_id`.
	pub async fn room(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<Option<NativeChatRoom>, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.read(move |conn| {
			dao::load_room(conn, &product, &room_id)?
				.map(|room| room_summary(conn, &product, &room))
				.transpose()
		})
		.await
	}

	/// Messages of one room in local display order.
	pub async fn messages(
		&self,
		product_id: &ProductId,
		room_id: &str,
		after_order: Option<i64>,
		limit: Option<u32>,
	) -> Result<Vec<NativeChatMessage>, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.read(move |conn| {
			let Some(room) = dao::load_room(conn, &product, &room_id)? else {
				return Ok(Vec::new());
			};
			let limit = limit.map(i64::from).unwrap_or(-1);
			let mut stmt = conn.prepare(
				"SELECT stored_id, chat_key, room_id, author, origin_participant_id, timestamp, body, body_kind, searchable_content, status, reply_to, edited_at, request, unread, order_seq, revision_body, revision_edited_at FROM chat_messages WHERE chat_key = ?1 AND (?2 IS NULL OR order_seq > ?2) ORDER BY order_seq ASC LIMIT ?3",
			)?;
			let rows = stmt
				.query_map(params![room.chat_key, after_order, limit], dao::message_row_from)?
				.collect::<Result<Vec<_>, _>>()?;
			rows.iter().map(|row| native_message_from_row(conn, row)).collect()
		})
		.await
	}

	/// Find messages of `product_id` whose searchable text contains `query`.
	pub async fn search_messages(
		&self,
		product_id: &ProductId,
		query: &str,
		limit: u32,
	) -> Result<Vec<NativeChatMessage>, ChatStoreError> {
		let product = product_id.clone();
		let pattern = format!("%{}%", escape_like(query));
		self.read(move |conn| {
			let limit = i64::from(limit.min(200));
			let mut stmt = conn.prepare(
				"SELECT m.stored_id, m.chat_key, m.room_id, m.author, m.origin_participant_id, m.timestamp, m.body, m.body_kind, m.searchable_content, m.status, m.reply_to, m.edited_at, m.request, m.unread, m.order_seq, m.revision_body, m.revision_edited_at FROM chat_messages m JOIN chat_rooms r ON r.chat_key = m.chat_key WHERE r.product_id = ?1 AND m.searchable_content LIKE ?2 ESCAPE '\\' ORDER BY m.order_seq DESC LIMIT ?3",
			)?;
			let rows = stmt
				.query_map(params![product.as_str(), pattern, limit], dao::message_row_from)?
				.collect::<Result<Vec<_>, _>>()?;
			rows.iter().map(|row| native_message_from_row(conn, row)).collect()
		})
		.await
	}
}

fn room_badge_kind(kind: i64) -> Result<NativeChatBadgeKind, ChatStoreError> {
	match kind {
		0 => Ok(NativeChatBadgeKind::HostDefault),
		1 => Ok(NativeChatBadgeKind::UnreadCount),
		2 => Ok(NativeChatBadgeKind::Image),
		other => {
			Err(ChatStoreError::InvalidData { reason: format!("unknown chat badge kind {other}") })
		},
	}
}

fn room_summary(
	conn: &Connection,
	product_id: &ProductId,
	room: &RoomRow,
) -> Result<NativeChatRoom, ChatStoreError> {
	let config = dao::room_config(room);
	let badge_kind = room_badge_kind(room.badge_kind)?;
	let unseen_count: i64 = conn.query_row(
		r#"SELECT COUNT(*)
		   FROM chat_messages
		   WHERE chat_key = ?1 AND unread = 1 AND author != ?2 AND body_kind != 2"#,
		params![room.chat_key, dao::author_code(ChatMessageAuthor::User)],
		|row| row.get(0),
	)?;
	let unseen_reaction: bool = conn.query_row(
		r#"SELECT EXISTS(
		       SELECT 1
		       FROM chat_message_reactions r
		       JOIN chat_messages m ON m.stored_id = r.stored_id
		       WHERE m.chat_key = ?1 AND r.seen = 0
		   )"#,
		params![room.chat_key],
		|row| row.get::<_, i64>(0).map(|value| value != 0),
	)?;
	let sql = format!(
		"SELECT {MESSAGE_COLUMNS} FROM chat_messages WHERE chat_key = ?1 AND body_kind != 2 ORDER BY order_seq DESC LIMIT 1"
	);
	let last = conn.query_row(&sql, params![room.chat_key], dao::message_row_from).optional()?;
	let (last_message, last_message_order, last_message_timestamp, last_revision) = match &last {
		Some(message) => {
			let body = dao::decode_body(&message.body)?;
			let preview = ChatPreviewMessage {
				message_id: chat_rooms::chat_product_message_id(&room.chat_key, &message.stored_id),
				origin: ChatMessageOrigin { participant_id: message.origin_participant_id.clone() },
				timestamp: message.timestamp,
				body,
				status: dao::status_from_code(message.status)?,
				reply_to: message
					.reply_to
					.as_deref()
					.map(|id| chat_rooms::chat_product_message_id(&room.chat_key, id)),
				edited_at: message.edited_at,
				request: message.request,
			};
			let revision = message
				.revision_body
				.as_ref()
				.map(|bytes| -> Result<NativeChatRevision, ChatStoreError> {
					Ok(NativeChatRevision {
						body: dao::decode_body(bytes)?,
						edited_at: message.revision_edited_at,
					})
				})
				.transpose()?;
			(Some(preview), Some(message.order_seq), Some(message.timestamp), revision)
		},
		None => (None, None, None, None),
	};
	Ok(NativeChatRoom {
		product_id: product_id.clone(),
		room_id: room.room_id.clone(),
		name: room.name.clone(),
		description: room.description.clone(),
		icon: dao::room_icon(room),
		placeholder: room.placeholder.clone(),
		footer: dao::room_footer(room),
		config,
		stored_config: room.config.clone(),
		config_generation: room.config_generation,
		stored_preview: room.preview.clone(),
		badge_kind,
		badge_count: dao::to_u32(room.badge_count),
		unseen_count: dao::to_u32(unseen_count),
		unseen_reaction,
		last_message,
		last_message_stored_id: last.as_ref().map(|message| message.stored_id.clone()),
		last_message_order,
		last_message_timestamp,
		last_revision,
		created_at: room.created_at,
		updated_at: room.updated_at,
	})
}

/// Read the body, reactions and revision for a native message.
pub fn native_message_from_row(
	conn: &Connection,
	row: &MessageRow,
) -> Result<NativeChatMessage, ChatStoreError> {
	let body = dao::decode_body(&row.body)?;
	let reactions = load_reactions(conn, &row.stored_id)?;
	let revision = row
		.revision_body
		.as_ref()
		.map(|bytes| -> Result<NativeChatRevision, ChatStoreError> {
			Ok(NativeChatRevision {
				body: dao::decode_body(bytes)?,
				edited_at: row.revision_edited_at,
			})
		})
		.transpose()?;
	Ok(NativeChatMessage {
		stored_id: row.stored_id.clone(),
		message_id: chat_rooms::chat_product_message_id(&row.chat_key, &row.stored_id),
		room_id: row.room_id.clone(),
		author: dao::author_from_code(row.author)?,
		origin: ChatMessageOrigin { participant_id: row.origin_participant_id.clone() },
		timestamp: row.timestamp,
		body,
		status: dao::status_from_code(row.status)?,
		reply_to: row.reply_to.clone(),
		reply_to_message_id: row
			.reply_to
			.as_deref()
			.map(|id| chat_rooms::chat_product_message_id(&row.chat_key, id)),
		edited_at: row.edited_at,
		request: row.request,
		order: row.order_seq,
		unread: row.unread,
		reactions,
		revision,
	})
}

fn load_reactions(
	conn: &Connection,
	stored_id: &str,
) -> Result<Vec<ChatReactionSummary>, ChatStoreError> {
	let mut stmt = conn.prepare(
		r#"SELECT emoji, participant_id, seen
		   FROM chat_message_reactions
		   WHERE stored_id = ?1
		   ORDER BY emoji ASC, participant_id ASC"#,
	)?;
	let mut reactions: BTreeMap<String, (u32, bool, bool)> = BTreeMap::new();
	let rows = stmt.query_map(params![stored_id], |row| {
		Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)? != 0))
	})?;
	for row in rows {
		let (emoji, participant_id, seen) = row?;
		let entry = reactions.entry(emoji).or_insert((0, false, false));
		entry.0 = entry.0.saturating_add(1);
		if participant_id == "user" {
			entry.1 = true;
		}
		if !seen {
			entry.2 = true;
		}
	}
	Ok(reactions
		.into_iter()
		.map(|(emoji, (count, reacted_by_user, unseen))| ChatReactionSummary {
			emoji,
			count,
			reacted_by_user,
			unseen,
		})
		.collect())
}

/// Read badge contributions without starting the host runtime.
pub fn query_badge_projection(conn: &Connection) -> Result<ChatBadgeProjection, ChatStoreError> {
	use core::str::FromStr;

	let mut stmt = conn.prepare(
		r#"SELECT product_id, room_id, badge_kind, badge_count, unread_messages, contribution
		   FROM chat_badge_contributions
		   ORDER BY product_id, room_id"#,
	)?;
	let rooms = stmt
		.query_map([], |row| {
			Ok((
				row.get::<_, String>(0)?,
				row.get::<_, String>(1)?,
				row.get::<_, i64>(2)?,
				row.get::<_, i64>(3)?,
				row.get::<_, i64>(4)?,
				row.get::<_, i64>(5)?,
			))
		})?
		.collect::<Result<Vec<_>, _>>()?;
	let mut total = 0u64;
	let mut projections = Vec::with_capacity(rooms.len());
	for (product_id, room_id, badge_kind, badge_count, unread_messages, contribution) in rooms {
		let product =
			ProductId::from_str(&product_id).map_err(|error| ChatStoreError::InvalidData {
				reason: format!("stored product id {product_id:?}: {error}"),
			})?;
		let badge_kind = room_badge_kind(badge_kind)?;
		let unread_messages = dao::to_u32(unread_messages);
		let badge_count = dao::to_u32(badge_count);
		let contribution = dao::to_u32(contribution);
		total = total.saturating_add(u64::from(contribution));
		projections.push(ChatRoomBadgeProjection {
			product_id: product,
			room_id,
			badge_kind,
			badge_count,
			unread_messages,
			contribution,
		});
	}
	Ok(ChatBadgeProjection { total, rooms: projections })
}

fn escape_like(input: &str) -> String {
	input.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}
