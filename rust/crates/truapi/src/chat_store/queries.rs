//! Room, message and badge projections for native readers.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params, types::Value, vtab::array::Array};
use truapi::latest::{
	ChatMessageOrigin, ChatMessageStatus, ChatPreviewMessage, ChatReactionSummary,
};

use super::{
	ChatBadgeProjection, ChatRoomBadgeProjection, ChatStoreError, MessageRow, NativeChatBadgeKind,
	NativeChatMessage, NativeChatRevision, NativeChatRoom, PendingUndos, RoomRow, SqliteChatStore,
	UserActionOrigin, dao,
	dao::{MESSAGE_COLUMNS, ROOM_COLUMNS},
	outbox,
};
use crate::{
	ProductId,
	host_logic::chat_rooms::{self, ChatMessageAuthor},
};

impl PendingUndos {
	/// Direct edits and reactions on accepted messages have no durable entry.
	/// Hide their optimistic rows from a replacement session until settlement.
	/// Keep the ordering guard through the read so another optimistic write
	/// cannot commit between collecting these orders and selecting the rows.
	fn hidden_orders(&self, store: &SqliteChatStore) -> Vec<Value> {
		let mut hidden = Vec::new();
		for (ticket, undo) in &self.reactions {
			if let Some((message, _)) = undo.target() &&
				ticket.upgrade().is_some_and(|origin| !origin.is_current(store))
			{
				hidden.push(Value::Integer(message.order));
			}
		}
		for edits in &self.edits {
			if edits
				.edits
				.iter()
				.any(|edit| edit.ticket.upgrade().is_some_and(|origin| !origin.is_current(store)))
			{
				hidden.push(Value::Integer(edits.message.order));
			}
		}
		hidden
	}
}

impl SqliteChatStore {
	fn can_show(&self, origin: Option<&UserActionOrigin>, account: Option<[u8; 32]>) -> bool {
		self.signed_in_account() == account &&
			origin.is_none_or(|origin| origin.session.is_none() || origin.is_current(self))
	}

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
		let origin = UserActionOrigin::capture(self, None);
		let account = self.signed_in_account();
		let pending = self.user_action_order.lock().await;
		let hidden = pending.hidden_orders(self);
		let rooms = self
			.read(move |conn| {
				const SQL: &str = const_format::concatcp!(
					r#"SELECT "#,
					ROOM_COLUMNS,
					r#"
					FROM chat_rooms
					WHERE product_id = ?1
					ORDER BY room_id"#,
				);
				let hidden = Array::new(hidden);
				let mut stmt = conn.prepare(SQL)?;
				let rooms = stmt
					.query_map(params![product.as_str()], dao::room_from_row)?
					.collect::<Result<Vec<_>, _>>()?;
				rooms
					.iter()
					.map(|room| room_summary(conn, &product, room, account.as_ref(), &hidden))
					.collect()
			})
			.await?;
		Ok(if self.can_show(origin.as_ref(), account) { rooms } else { Vec::new() })
	}

	/// One room of `product_id`.
	pub async fn room(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<Option<NativeChatRoom>, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let origin = UserActionOrigin::capture(self, None);
		let account = self.signed_in_account();
		let pending = self.user_action_order.lock().await;
		let hidden = pending.hidden_orders(self);
		let room = self
			.read(move |conn| {
				let hidden = Array::new(hidden);
				dao::load_room(conn, &product, &room_id)?
					.map(|room| room_summary(conn, &product, &room, account.as_ref(), &hidden))
					.transpose()
			})
			.await?;
		Ok(room.filter(|_| self.can_show(origin.as_ref(), account)))
	}

	/// Messages of one room in local display order. A message of the user the
	/// outbox of the signed-in account holds carries its outbox status.
	pub async fn messages(
		&self,
		product_id: &ProductId,
		room_id: &str,
		after_order: Option<i64>,
		limit: Option<u32>,
	) -> Result<Vec<NativeChatMessage>, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let origin = UserActionOrigin::capture(self, None);
		let account = self.signed_in_account();
		let pending = self.user_action_order.lock().await;
		let hidden = pending.hidden_orders(self);
		let messages = self
			.read(move |conn| {
				let Some(room) = dao::load_room(conn, &product, &room_id)? else {
					return Ok(Vec::new());
				};
				let limit = limit.map(i64::from).unwrap_or(-1);
				const SQL: &str = const_format::concatcp!(
					VISIBLE_MESSAGES,
					r#"
						AND chat_key = ?3 AND (?4 IS NULL OR order_seq > ?4)
						ORDER BY order_seq ASC
						LIMIT ?5"#,
				);
				let mut stmt = conn.prepare(SQL)?;
				let rows = stmt
					.query_map(
						params![
							account.as_ref().map(|key| key.as_slice()),
							Array::new(hidden),
							room.chat_key,
							after_order,
							limit,
						],
						dao::message_row_from,
					)?
					.collect::<Result<Vec<_>, _>>()?;
				let statuses = match &account {
					Some(account) => outbox::stored_statuses(conn, account, &room.chat_key)?,
					None => BTreeMap::new(),
				};
				rows.iter()
					.map(|row| -> Result<NativeChatMessage, ChatStoreError> {
						let mut message = native_message_from_row(conn, row)?;
						if message.author == ChatMessageAuthor::User &&
							matches!(
								message.status,
								ChatMessageStatus::Preparing | ChatMessageStatus::Failed
							) {
							message.outbox =
								statuses.get(&(row.stored_id.clone(), row.order_seq)).cloned();
						}
						Ok(message)
					})
					.collect()
			})
			.await?;
		if !self.can_show(origin.as_ref(), account) {
			return Ok(Vec::new());
		}
		Ok(messages)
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
		let origin = UserActionOrigin::capture(self, None);
		let account = self.signed_in_account();
		let pending = self.user_action_order.lock().await;
		let hidden = pending.hidden_orders(self);
		let messages = self
			.read(move |conn| {
				let limit = i64::from(limit.min(200));
				const SQL: &str = const_format::concatcp!(
					VISIBLE_MESSAGES,
					r#"
						AND chat_key IN (
							SELECT chat_key
							FROM chat_rooms
							WHERE product_id = ?3
						)
						AND searchable_content LIKE ?4 ESCAPE '\'
						ORDER BY order_seq DESC
						LIMIT ?5"#,
				);
				let mut stmt = conn.prepare(SQL)?;
				let rows = stmt
					.query_map(
						params![
							account.as_ref().map(|key| key.as_slice()),
							Array::new(hidden),
							product.as_str(),
							pattern,
							limit
						],
						dao::message_row_from,
					)?
					.collect::<Result<Vec<_>, _>>()?;
				rows.iter().map(|row| native_message_from_row(conn, row)).collect()
			})
			.await?;
		Ok(if self.can_show(origin.as_ref(), account) { messages } else { Vec::new() })
	}
}

// Even a delivered message can still show an optimistic edit or reaction.
// Its outbox row, not its receipt, decides whether it is private to ?1.
const VISIBLE_MESSAGES: &str = const_format::concatcp!(
	r#"SELECT "#,
	MESSAGE_COLUMNS,
	r#"
	FROM chat_messages
	WHERE NOT EXISTS (
		SELECT 1
		FROM chat_outbox AS pending
		WHERE pending.stored_id = chat_messages.stored_id
			AND pending.stored_order = chat_messages.order_seq
			AND pending.account IS NOT ?1
	) AND order_seq NOT IN rarray(?2)"#,
);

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
	account: Option<&[u8; 32]>,
	hidden: &Array,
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
	const LAST_MESSAGE: &str = const_format::concatcp!(
		VISIBLE_MESSAGES,
		r#"
			AND chat_key = ?3 AND body_kind != 2
			ORDER BY order_seq DESC
			LIMIT 1"#,
	);
	let last = conn
		.query_row(
			LAST_MESSAGE,
			params![account.map(|key| key.as_slice()), hidden, room.chat_key],
			dao::message_row_from,
		)
		.optional()?;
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
					.map(|id| chat_rooms::chat_product_message_id(&room.chat_key, id))
					.or_else(|| message.reply_to_pending.clone()),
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
			.map(|id| chat_rooms::chat_product_message_id(&row.chat_key, id))
			.or_else(|| row.reply_to_pending.clone()),
		edited_at: row.edited_at,
		request: row.request,
		order: row.order_seq,
		unread: row.unread,
		reactions,
		revision,
		outbox: None,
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
