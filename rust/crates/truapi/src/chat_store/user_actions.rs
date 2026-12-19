//! Optimistic writes, verdicts and undo tracking for host-stored rooms.

use std::sync::{Arc, Weak};

use futures::channel::mpsc;
use rusqlite::{Connection, params};
use truapi::latest::{
	ChatMessageBody, ChatMessageStatus, ChatUserAction, ProductChatUserActionRequest,
};

use super::{
	ActedMessage, ChatActionUndo, ChatStoreError, NativeChatMessage, NativeChatRefusal,
	NativeChatRefusedAction, NativeChatSeenOutcome, NativeChatSendRoute, NativeChatSentMessage,
	OperationError, PendingChatUserAction, PendingEntry, PendingUndo, PendingUndos,
	RefusalSubscription, RoomRow, Shared, SqliteChatStore, StoredEdit, StoredRevision,
	UserActionOrigin, dao, database, feed, queries,
};
use crate::{
	CancellationToken, ProductId,
	host_logic::{
		chat_rooms,
		chat_rooms::{ChatMessageAuthor, ChatUserActionVerdict, ProductReason},
	},
	unix_time,
};

const INSERT_REACTION: &str = r#"
	INSERT OR IGNORE INTO chat_message_reactions (stored_id, participant_id, emoji, seen)
	VALUES (?1, 'user', ?2, 1)
"#;
const DELETE_REACTION: &str = r#"
	DELETE FROM chat_message_reactions
	WHERE stored_id = ?1 AND participant_id = 'user' AND emoji = ?2
"#;

impl Shared {
	/// Notify observers of the affected room and retire closed subscriptions.
	pub fn publish_refusal(
		&self,
		product_id: &ProductId,
		room_id: &str,
		refusal: NativeChatRefusal,
	) {
		self.refusals
			.lock()
			.expect("chat refusals lock poisoned")
			.retain(|subscription| {
				if subscription.product_id != *product_id || subscription.room_id != room_id {
					return !subscription.sender.is_closed();
				}
				subscription.sender.unbounded_send(refusal.clone()).is_ok()
			});
	}
}

impl ChatActionUndo {
	/// What the action changes: the body of a message for an edit, one emoji
	/// of the user on a message for a reaction. A later action with the same
	/// target decides the state an undo of this one returns to.
	fn target(&self) -> Option<(&ActedMessage, Option<&str>)> {
		match self {
			ChatActionUndo::RevertEdit { message, .. } |
			ChatActionUndo::ForgetEdit { message, .. } => Some((message, None)),
			ChatActionUndo::RemoveReaction { message, emoji } |
			ChatActionUndo::RestoreReaction { message, emoji } => Some((message, Some(emoji.as_str()))),
			ChatActionUndo::FailMessage { .. } | ChatActionUndo::Nothing => None,
		}
	}

	/// Take over the undo of `refused`, an earlier reaction with the same
	/// target that the product refused, so that undoing this reaction
	/// returns to the state before `refused`. Answers whether the targets
	/// matched.
	fn inherit_undo(&mut self, refused: &Self) -> bool {
		if refused.target().is_none() || refused.target() != self.target() {
			return false;
		}
		*self = refused.clone();
		true
	}

	/// The body an edit set, its edit mark and the state before it.
	fn edit(&self) -> Option<(&[u8], u64, &StoredRevision)> {
		match self {
			ChatActionUndo::RevertEdit { edited_at, body, previous, .. } |
			ChatActionUndo::ForgetEdit { edited_at, body, previous, .. } => {
				Some((body.as_slice(), *edited_at, previous))
			},
			_ => None,
		}
	}

	/// Whether `next`, a later edit, replaced the body this edit set.
	fn replaced_by(&self, next: &Self) -> bool {
		let (Some((body, edited_at, _)), Some((_, _, before))) = (self.edit(), next.edit()) else {
			return false;
		};
		before.body == body && before.edited_at == Some(edited_at)
	}

	/// Replace the state before this edit with `before`, the state before
	/// the refused edit this edit replaced. Answers the body this edit set.
	fn replace_previous(&mut self, before: &StoredRevision) -> Option<StoredEdit> {
		match self {
			ChatActionUndo::RevertEdit { edited_at, body, previous, .. } |
			ChatActionUndo::ForgetEdit { edited_at, body, previous, .. } => {
				*previous = before.clone();
				Some(StoredEdit { body: body.clone(), edited_at: *edited_at })
			},
			_ => None,
		}
	}

	/// Replace the revision before this edit, a refused edit, with `before`,
	/// the state before that edit.
	fn replace_revision(&mut self, before: &StoredRevision) {
		if let ChatActionUndo::RevertEdit { previous, .. } |
		ChatActionUndo::ForgetEdit { previous, .. } = self
		{
			previous.revision_body = Some(before.body.clone());
			previous.revision_edited_at = before.edited_at;
		}
	}

	/// This undo once a later change with the same target took over what the
	/// user sees. An edit can still leave the revision under `successor`, the
	/// edit that replaced it; nothing else changes.
	fn superseded(&self, successor: Option<StoredEdit>) -> Self {
		match self {
			ChatActionUndo::RevertEdit { message, edited_at, body, previous } => {
				ChatActionUndo::ForgetEdit {
					message: message.clone(),
					edited_at: *edited_at,
					body: body.clone(),
					previous: previous.clone(),
					successor,
				}
			},
			ChatActionUndo::ForgetEdit { message, edited_at, body, previous, successor: known } => {
				ChatActionUndo::ForgetEdit {
					message: message.clone(),
					edited_at: *edited_at,
					body: body.clone(),
					previous: previous.clone(),
					successor: successor.or_else(|| known.clone()),
				}
			},
			_ => ChatActionUndo::Nothing,
		}
	}
}

impl PendingEntry {
	/// Whether this edit replaced the body that the edit `ticket` set.
	fn follows(&self, ticket: &Weak<()>) -> bool {
		self.replaced.as_ref().is_some_and(|replaced| replaced.ptr_eq(ticket))
	}
}

impl PendingChatUserAction {
	/// The signing session the user acted in, absent if signed out.
	pub fn session(&self) -> Option<&CancellationToken> {
		self.origin.as_ref()?.session.as_ref()
	}

	/// The name of the action, for the log, which never holds what the user
	/// wrote.
	pub fn kind(&self) -> &'static str {
		match &self.request.action {
			ChatUserAction::NewMessage { .. } => "NewMessage",
			ChatUserAction::EditMessage { .. } => "EditMessage",
			ChatUserAction::ReactionPlaced { .. } => "ReactionPlaced",
			ChatUserAction::ReactionRemoved { .. } => "ReactionRemoved",
			ChatUserAction::Seen { .. } => "Seen",
			_ => "Other",
		}
	}
}

impl PendingUndos {
	fn track(&mut self, mut action: PendingChatUserAction) -> Option<PendingChatUserAction> {
		let PendingUndo::Direct(undo) = action.undo else {
			unreachable!("only the store tracks newly committed actions");
		};
		if undo.target().is_none() {
			action.undo = PendingUndo::Direct(undo);
			return Some(action);
		}
		self.0.retain(|entry| entry.ticket.strong_count() != 0);
		if action.origin.is_none() {
			// A local change between owners is final, not a missing verdict.
			self.0.retain(|entry| entry.undo.target() != undo.target());
			return None;
		}
		let replaced = self
			.0
			.iter()
			.rev()
			.find(|entry| entry.undo.target() == undo.target())
			.filter(|entry| entry.undo.replaced_by(&undo))
			.map(|entry| entry.ticket.clone());
		let ticket = Arc::new(());
		self.0.push(PendingEntry { ticket: Arc::downgrade(&ticket), replaced, undo });
		action.undo = PendingUndo::Tracked(ticket);
		Some(action)
	}

	fn settle(&mut self, pending: PendingUndo, verdict: &ChatUserActionVerdict) -> ChatActionUndo {
		let ticket = match pending {
			PendingUndo::Direct(undo) => return undo,
			PendingUndo::Tracked(ticket) => Arc::downgrade(&ticket),
		};
		let Some(index) = self.0.iter().position(|entry| entry.ticket.ptr_eq(&ticket)) else {
			return ChatActionUndo::Nothing;
		};
		let PendingEntry { replaced, undo, .. } = self.0.remove(index);
		let (earlier, later) = self.0.split_at_mut(index);
		if !matches!(verdict, ChatUserActionVerdict::Refused { .. }) {
			// A late refusal cannot undo a newer change the product took. The
			// edit this one replaced can still leave the revision under it.
			let shown = undo
				.edit()
				.map(|(body, edited_at, _)| StoredEdit { body: body.to_vec(), edited_at });
			for prior in earlier.iter_mut().filter(|prior| prior.undo.target() == undo.target()) {
				let replaced_here =
					replaced.as_ref().is_some_and(|replaced| replaced.ptr_eq(&prior.ticket));
				prior.undo = prior.undo.superseded(shown.clone().filter(|_| replaced_here));
			}
			return undo;
		}
		let Some((_, _, before)) = undo.edit() else {
			let inherited = later
				.iter_mut()
				.any(|entry| entry.ticket.strong_count() != 0 && entry.undo.inherit_undo(&undo));
			return if inherited { ChatActionUndo::Nothing } else { undo };
		};
		let Some(next) = later.iter().position(|entry| entry.follows(&ticket)) else {
			return undo;
		};
		// The edit that replaced this one now replaces the state before it,
		// and undoes both. Only the revision under it can still name this one.
		let successor = &mut later[next];
		successor.replaced = replaced;
		let shown = successor.undo.replace_previous(before);
		let spliced = successor.ticket.clone();
		for entry in later.iter_mut().filter(|entry| entry.follows(&spliced)) {
			entry.undo.replace_revision(before);
		}
		undo.superseded(shown)
	}
}

impl SqliteChatStore {
	/// The refusals of `room_id` of `product_id` from now on. A refusal made
	/// before this call, or after the receiver is dropped, never arrives.
	pub fn subscribe_refusals(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> mpsc::UnboundedReceiver<NativeChatRefusal> {
		let (sender, receiver) = mpsc::unbounded();
		let subscription = RefusalSubscription {
			product_id: product_id.clone(),
			room_id: room_id.to_owned(),
			sender,
		};
		self.shared
			.refusals
			.lock()
			.expect("chat refusals lock poisoned")
			.push(subscription);
		receiver
	}

	/// Hand user actions the store made in a committed write to the owner
	/// that routed them. An action whose owner stopped or was replaced since
	/// went nowhere, so the store refuses it: a new message fails and an edit
	/// or a reaction is undone.
	async fn submit(&self, pending: &mut PendingUndos, actions: Vec<PendingChatUserAction>) {
		let unsent: Vec<PendingChatUserAction> = {
			let owner = self.lock_owner();
			actions
				.into_iter()
				.filter_map(|action| pending.track(action))
				.filter_map(|mut action| {
					let Some(current) = owner.as_ref() else { return Some(action) };
					let Some(origin) = action.origin.as_mut() else { return Some(action) };
					if current.id != origin.owner {
						return Some(action);
					}
					// A first registration may have committed while the write
					// waited. Never replace a previously captured declaration.
					if origin.worker.is_none() {
						origin.worker = current.worker(&action.product_id, &action.request.room_id);
					}
					(current.sink)(action)
				})
				.collect()
		};
		for action in unsent {
			let verdict = ChatUserActionVerdict::Refused {
				reason: "the runtime that took the room's user actions stopped",
				product_reason: None,
			};
			if let Err(error) = self.write_verdict(pending, action, verdict).await {
				tracing::warn!(%error, "the chat store did not refuse an unsent user action");
			}
		}
	}

	/// Capture the session and declaration before any wait, but decide routing
	/// against the owner in the transaction. A write that waited behind a
	/// declaration or deletion of the room writes nothing, even to a room
	/// that no Worker registered.
	async fn write_user_action<T, F>(
		&self,
		origin: Option<UserActionOrigin>,
		declaration: Arc<CancellationToken>,
		write: F,
	) -> Result<T, ChatStoreError>
	where
		F: FnOnce(
				&Connection,
				Option<UserActionOrigin>,
			) -> Result<(T, Vec<PendingChatUserAction>), ChatStoreError>
			+ Send
			+ 'static,
		T: Send + 'static,
	{
		let mut order = self.user_action_order.lock_arc().await;
		if declaration.is_cancelled() {
			return Err(OperationError::RouteExpired.into());
		}
		let store = self.clone();
		database::complete_write(async move {
			let owner = store.clone();
			let (value, actions) = store
				.write(move |conn| {
					let current = owner.user_action_owner();
					if current != origin.as_ref().map(|origin| origin.owner) ||
						origin.as_ref().is_some_and(UserActionOrigin::expired)
					{
						return Err(OperationError::RouteExpired.into());
					}
					write(conn, origin)
				})
				.await?;
			store.submit(&mut order, actions).await;
			Ok(value)
		})
		.await
	}

	/// Edit a message the user wrote in a host-stored product room.
	pub async fn edit_user_message(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_id: &str,
		body: ChatMessageBody,
		edited_at: Option<u64>,
	) -> Result<NativeChatMessage, ChatStoreError> {
		let origin = self.action_origin(product_id, room_id);
		let declaration = self.declaration(product_id, room_id);
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let message_id = message_id.to_owned();
		self.write_user_action(origin, declaration, move |conn, origin| {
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
			let action = ChatUserAction::EditMessage {
				message_id: chat_rooms::chat_product_message_id(&room.chat_key, &stored_id),
				body,
			};
			let undo = ChatActionUndo::RevertEdit {
				message: ActedMessage { stored_id, order: current.order_seq },
				edited_at,
				body: body_bytes,
				previous: StoredRevision {
					body: current.body,
					edited_at: current.edited_at,
					revision_body: current.revision_body,
					revision_edited_at: current.revision_edited_at,
				},
			};
			let actions = pending_actions(origin, &product, &room, action, undo);
			Ok((queries::native_message_from_row(conn, &row)?, actions))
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
		let origin = self.action_origin(product_id, room_id);
		let declaration = self.declaration(product_id, room_id);
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let message_id = message_id.to_owned();
		let emoji = emoji.to_owned();
		self
			.write_user_action(origin, declaration, move |conn, origin| {
				let room =
					dao::load_room(conn, &product, &room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
				let stored_id = dao::resolve_message_id(conn, &room.chat_key, &message_id)?;
				let inserted = conn.execute(
					"INSERT OR IGNORE INTO chat_message_reactions (stored_id, participant_id, emoji, seen) VALUES (?1, 'user', ?2, 1)",
					params![stored_id, emoji],
				)?;
				if inserted == 0 {
					return Ok(((), Vec::new()));
				}
				database::bump_revision(conn)?;
				let action = ChatUserAction::ReactionPlaced {
					message_id: chat_rooms::chat_product_message_id(&room.chat_key, &stored_id),
					emoji: emoji.clone(),
				};
				let message = acted_message(conn, stored_id)?;
				let undo = ChatActionUndo::RemoveReaction { message, emoji };
				Ok(((), pending_actions(origin, &product, &room, action, undo)))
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
		let origin = self.action_origin(product_id, room_id);
		let declaration = self.declaration(product_id, room_id);
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let message_id = message_id.to_owned();
		let emoji = emoji.to_owned();
		self
			.write_user_action(origin, declaration, move |conn, origin| {
				let room =
					dao::load_room(conn, &product, &room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
				let stored_id = dao::resolve_message_id(conn, &room.chat_key, &message_id)?;
				let deleted = conn.execute(
					"DELETE FROM chat_message_reactions WHERE stored_id = ?1 AND participant_id = 'user' AND emoji = ?2",
					params![stored_id, emoji],
				)?;
				if deleted == 0 {
					return Ok(((), Vec::new()));
				}
				database::bump_revision(conn)?;
				let action = ChatUserAction::ReactionRemoved {
					message_id: chat_rooms::chat_product_message_id(&room.chat_key, &stored_id),
					emoji: emoji.clone(),
				};
				let message = acted_message(conn, stored_id)?;
				let undo = ChatActionUndo::RestoreReaction { message, emoji };
				Ok(((), pending_actions(origin, &product, &room, action, undo)))
			})
			.await
	}

	/// Store a message the user wrote, and decide in the same transaction who
	/// tells the product: the core, as a user action, for a room registered
	/// for user actions, else the host, as a `MessagePosted` action.
	pub async fn append_user_message(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_id: Option<String>,
		body: ChatMessageBody,
		reply_to: Option<String>,
		timestamp: Option<u64>,
	) -> Result<NativeChatSentMessage, ChatStoreError> {
		let origin = self.action_origin(product_id, room_id);
		let declaration = self.declaration(product_id, room_id);
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self
			.write_user_action(origin, declaration, move |conn, origin| {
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
				let route = if routing_owner(origin.clone(), &room).is_some() {
					NativeChatSendRoute::UserAction
				} else {
					NativeChatSendRoute::MessagePosted
				};
				let status = match route {
					NativeChatSendRoute::UserAction => ChatMessageStatus::Preparing,
					NativeChatSendRoute::MessagePosted => ChatMessageStatus::Sent,
				};
				let (body_bytes, body_kind, searchable) = dao::encode_body_parts(&body);
				let order = dao::next_order(conn)?;
				let timestamp = timestamp.unwrap_or_else(unix_time::current_unix_millis);
				conn.execute(
					"INSERT INTO chat_messages (stored_id, chat_key, room_id, author, origin_participant_id, timestamp, body, body_kind, searchable_content, status, reply_to, edited_at, request, unread, order_seq, revision_body, revision_edited_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, NULL, 0, 0, ?12, NULL, NULL)",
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
						dao::status_code(status),
						reply_to,
						order,
					],
				)?;
				database::bump_revision(conn)?;
				let row = dao::load_message_row(conn, &room.chat_key, &stored_id)?
					.ok_or(ChatStoreError::UnknownMessage)?;
				let action = ChatUserAction::NewMessage {
					body,
					reply_to: reply_to.map(|id| chat_rooms::chat_product_message_id(&room.chat_key, &id)),
					message_id: Some(stored_id.clone()),
					timestamp: Some(timestamp),
				};
				let undo = ChatActionUndo::FailMessage {
					message: ActedMessage { stored_id, order },
				};
				let actions = pending_actions(origin, &product, &room, action, undo);
				let message = queries::native_message_from_row(conn, &row)?;
				Ok((NativeChatSentMessage { message, route }, actions))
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
		let origin = self.action_origin(product_id, room_id);
		let declaration = self.declaration(product_id, room_id);
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self
			.write_user_action(origin, declaration, move |conn, origin| {
				let room =
					dao::load_room(conn, &product, &room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
				let seen = unread_from_others(conn, &room.chat_key, through_order)?;
				let messages = conn.execute(
					"UPDATE chat_messages SET unread = 0 WHERE chat_key = ?1 AND unread = 1 AND (?2 IS NULL OR order_seq <= ?2)",
					params![room.chat_key, through_order],
				)?;
				let reactions = conn.execute(
					"UPDATE chat_message_reactions SET seen = 1 WHERE seen = 0 AND stored_id IN (SELECT stored_id FROM chat_messages WHERE chat_key = ?1 AND (?2 IS NULL OR order_seq <= ?2))",
					params![room.chat_key, through_order],
				)?;
				let revision = if messages > 0 || reactions > 0 {
					database::bump_revision(conn)?
				} else {
					database::commit_revision_in(conn)?
				};
				let outcome = NativeChatSeenOutcome {
					messages: dao::count_u32(messages),
					reactions: dao::count_u32(reactions),
					commit_revision: revision,
				};
				Ok((outcome, seen_actions(origin, &product, &room, seen)))
			})
			.await
	}

	/// Mark only the indicated messages and reactions seen, by product-visible
	/// id.
	pub async fn mark_messages_seen(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_ids: Vec<String>,
		reaction_message_ids: Vec<String>,
	) -> Result<NativeChatSeenOutcome, ChatStoreError> {
		let origin = self.action_origin(product_id, room_id);
		let declaration = self.declaration(product_id, room_id);
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.write_user_action(origin, declaration, move |conn, origin| {
			let room =
				dao::load_room(conn, &product, &room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
			let resolve = |ids: Vec<String>| -> Result<Vec<String>, ChatStoreError> {
				let mut stored = Vec::new();
				for id in ids {
					match dao::resolve_message_id(conn, &room.chat_key, &id) {
						Ok(stored_id) => stored.push(stored_id),
						Err(ChatStoreError::UnknownMessage) => continue,
						Err(error) => return Err(error),
					}
				}
				Ok(stored)
			};
			let message_ids = resolve(message_ids)?;
			let reaction_message_ids = resolve(reaction_message_ids)?;
			let mut seen = Vec::new();
			for stored_id in &message_ids {
				if !seen.contains(stored_id) &&
					unread_from_another(conn, &room.chat_key, stored_id)?
				{
					seen.push(stored_id.clone());
				}
			}
			let mark = |ids: &[String], sql: &str| -> Result<u32, ChatStoreError> {
				let mut statement = conn.prepare(sql)?;
				let mut count = 0;
				for id in ids {
					count += statement.execute([id])?;
				}
				Ok(dao::count_u32(count))
			};
			let messages = mark(
				&message_ids,
				"UPDATE chat_messages SET unread = 0 WHERE stored_id = ?1 AND unread = 1",
			)?;
			let reactions = mark(
				&reaction_message_ids,
				"UPDATE chat_message_reactions SET seen = 1 WHERE stored_id = ?1 AND seen = 0",
			)?;
			let commit_revision = if messages > 0 || reactions > 0 {
				database::bump_revision(conn)?
			} else {
				database::commit_revision_in(conn)?
			};
			let outcome = NativeChatSeenOutcome { messages, reactions, commit_revision };
			Ok((outcome, seen_actions(origin, &product, &room, seen)))
		})
		.await
	}

	/// Write what the product's answer to a user action means: a taken new
	/// message is `Sent`, and a refused action is undone. A new message whose
	/// outcome is unknown is `Failed`, which a later receipt of delivery still
	/// moves on; an edit or a reaction whose outcome is unknown stays. A
	/// verdict on a message the store deleted and kept again under the same id
	/// changes nothing. A refused action whose undo a later action inherited
	/// is not undone here: that action undoes both. A refused edit that a
	/// later edit replaced only leaves the revision that names it, so the
	/// message never shows an edit the product refused as its revision.
	pub async fn settle_user_action(
		&self,
		action: PendingChatUserAction,
		verdict: ChatUserActionVerdict,
	) -> Result<(), ChatStoreError> {
		let mut order = self.user_action_order.lock().await;
		self.write_verdict(&mut order, action, verdict).await
	}

	async fn write_verdict(
		&self,
		pending: &mut PendingUndos,
		action: PendingChatUserAction,
		verdict: ChatUserActionVerdict,
	) -> Result<(), ChatStoreError> {
		let undo = pending.settle(action.undo, &verdict);
		if matches!(undo, ChatActionUndo::Nothing) {
			return Ok(());
		}
		let product_id = action.product_id.clone();
		let room_id = action.request.room_id.clone();
		let refusal = match &verdict {
			// The message shows a later edit, so the user sees no refusal.
			ChatUserActionVerdict::Refused { .. }
				if matches!(undo, ChatActionUndo::ForgetEdit { .. }) =>
			{
				None
			},
			ChatUserActionVerdict::Refused { product_reason, .. } => {
				refusal_of(&action.request.action, product_reason.clone())
			},
			ChatUserActionVerdict::Accepted | ChatUserActionVerdict::Unknown { .. } => None,
		};
		let undone = self
			.write(move |conn| {
				let changed = match (verdict, undo) {
					(ChatUserActionVerdict::Accepted, ChatActionUndo::FailMessage { message }) => {
						advance_acted_status(conn, &message, ChatMessageStatus::Sent)?
					},
					(
						ChatUserActionVerdict::Unknown { .. },
						ChatActionUndo::FailMessage { message },
					) => advance_acted_status(conn, &message, ChatMessageStatus::Failed)?,
					(
						ChatUserActionVerdict::Accepted | ChatUserActionVerdict::Unknown { .. },
						_,
					) => false,
					(ChatUserActionVerdict::Refused { .. }, undo) => {
						return undo_user_action(conn, undo).and_then(|undone| {
							if undone {
								database::bump_revision(conn)?;
							}
							Ok(undone)
						});
					},
				};
				if changed {
					database::bump_revision(conn)?;
				}
				Ok(false)
			})
			.await?;
		// Only a refusal that still changed what the user sees is news: a later
		// change, or a message the room keeps again under the same id, makes it
		// stale.
		if let Some(refusal) = refusal.filter(|_| undone) &&
			action
				.origin
				.as_ref()
				.and_then(|origin| origin.session.as_ref())
				.is_some_and(|session| !session.is_cancelled())
		{
			self.shared.publish_refusal(&product_id, &room_id, refusal);
		}
		Ok(())
	}

	/// Mark `Failed` every message of the user still `Preparing`. Only the
	/// process that opened the store, before it sends anything, calls this:
	/// such a message was on its way when an earlier process stopped. Answers
	/// how many it marked.
	pub async fn fail_interrupted_sends(&self) -> Result<usize, ChatStoreError> {
		self.write(|conn| {
			let failed = conn.execute(
				"UPDATE chat_messages SET status = ?1 WHERE author = ?2 AND status = ?3",
				params![
					dao::status_code(ChatMessageStatus::Failed),
					dao::author_code(ChatMessageAuthor::User),
					dao::status_code(ChatMessageStatus::Preparing),
				],
			)?;
			if failed > 0 {
				database::bump_revision(conn)?;
			}
			Ok(failed)
		})
		.await
	}
}

/// Only a registration by the originating runtime routes the action.
fn routing_owner(origin: Option<UserActionOrigin>, room: &RoomRow) -> Option<UserActionOrigin> {
	origin.filter(|origin| room.user_actions_owner == origin.owner)
}

/// A routed user action or a local change that supersedes pending undos.
fn pending_actions(
	origin: Option<UserActionOrigin>,
	product_id: &ProductId,
	room: &RoomRow,
	action: ChatUserAction,
	undo: ChatActionUndo,
) -> Vec<PendingChatUserAction> {
	let origin = routing_owner(origin, room);
	if origin.is_none() && undo.target().is_none() {
		return Vec::new();
	}
	vec![PendingChatUserAction {
		product_id: product_id.clone(),
		request: ProductChatUserActionRequest { room_id: room.room_id.clone(), action },
		origin,
		config_generation: room.config_generation,
		undo: PendingUndo::Direct(undo),
	}]
}

/// One `Seen` user action for each message of `seen`, by stored id.
fn seen_actions(
	origin: Option<UserActionOrigin>,
	product_id: &ProductId,
	room: &RoomRow,
	seen: Vec<String>,
) -> Vec<PendingChatUserAction> {
	seen.into_iter()
		.flat_map(|stored_id| {
			let message_id = chat_rooms::chat_product_message_id(&room.chat_key, &stored_id);
			let action = ChatUserAction::Seen { message_id };
			pending_actions(origin.clone(), product_id, room, action, ChatActionUndo::Nothing)
		})
		.collect()
}

/// The condition on a message of another participant that the user can see
/// and has not seen yet: a message the product wrote that is not an event.
const UNREAD_FROM_OTHERS: &str = r#"unread = 1 AND author = 1 AND body_kind != 2"#;

/// Stored ids of the unread messages of others up to `through_order`, or all.
fn unread_from_others(
	conn: &Connection,
	chat_key: &str,
	through_order: Option<i64>,
) -> Result<Vec<String>, ChatStoreError> {
	const SQL: &str = const_format::concatcp!(
		r#"
			SELECT stored_id
			FROM chat_messages
			WHERE chat_key = ?1 AND "#,
		UNREAD_FROM_OTHERS,
		r#"
				AND (?2 IS NULL OR order_seq <= ?2)
			ORDER BY order_seq ASC
		"#
	);
	let mut statement = conn.prepare(SQL)?;
	let ids = statement
		.query_map(params![chat_key, through_order], |row| row.get(0))?
		.collect::<Result<Vec<String>, _>>()?;
	Ok(ids)
}

/// Whether the message at `stored_id` is an unread message of another.
fn unread_from_another(
	conn: &Connection,
	chat_key: &str,
	stored_id: &str,
) -> Result<bool, ChatStoreError> {
	const SQL: &str = const_format::concatcp!(
		r#"
			SELECT EXISTS(
				SELECT 1
				FROM chat_messages
				WHERE chat_key = ?1 AND stored_id = ?2 AND "#,
		UNREAD_FROM_OTHERS,
		r#"
			)
		"#
	);
	let found: i64 = conn.query_row(SQL, params![chat_key, stored_id], |row| row.get(0))?;
	Ok(found != 0)
}

/// Undo one refused user action, unless something newer replaced its effect.
/// Answers whether it changed the store.
pub fn undo_user_action(conn: &Connection, undo: ChatActionUndo) -> Result<bool, ChatStoreError> {
	match undo {
		ChatActionUndo::FailMessage { message } => {
			advance_acted_status(conn, &message, ChatMessageStatus::Failed)
		},
		ChatActionUndo::Nothing => Ok(false),
		ChatActionUndo::RevertEdit { message, .. } |
		ChatActionUndo::ForgetEdit { message, .. } |
		ChatActionUndo::RemoveReaction { message, .. } |
		ChatActionUndo::RestoreReaction { message, .. }
			if !still_stored(conn, &message)? =>
		{
			Ok(false)
		},
		ChatActionUndo::ForgetEdit {
			message: ActedMessage { stored_id, .. },
			edited_at,
			body,
			previous,
			successor,
		} => {
			// Only the revision under the edit that replaced this one, while
			// the message shows that edit, changes: a revision the product
			// took stays.
			let (shown_body, shown_at) =
				successor.map(|shown| (shown.body, dao::to_i64(shown.edited_at))).unzip();
			let forgotten = conn.execute(
				r#"
					UPDATE chat_messages
					SET revision_body = ?1, revision_edited_at = ?2
					WHERE stored_id = ?3 AND revision_body = ?4 AND revision_edited_at = ?5
						AND (?6 IS NULL OR (body = ?6 AND edited_at = ?7))
				"#,
				params![
					previous.body,
					previous.edited_at.map(dao::to_i64),
					stored_id,
					body,
					dao::to_i64(edited_at),
					shown_body,
					shown_at,
				],
			)?;
			Ok(forgotten > 0)
		},
		ChatActionUndo::RevertEdit {
			message: ActedMessage { stored_id, .. },
			edited_at,
			previous,
			..
		} => {
			let (body_kind, searchable) = {
				let (_, kind, searchable) =
					dao::encode_body_parts(&dao::decode_body(&previous.body)?);
				(kind, searchable)
			};
			// A later edit of the user moved the edit mark on: that edit is
			// what the message shows now.
			let reverted = conn.execute(
				r#"
					UPDATE chat_messages
					SET body = ?1, body_kind = ?2, searchable_content = ?3, edited_at = ?4,
						revision_body = ?5, revision_edited_at = ?6
					WHERE stored_id = ?7 AND edited_at = ?8
				"#,
				params![
					previous.body,
					body_kind,
					searchable,
					previous.edited_at.map(dao::to_i64),
					previous.revision_body,
					previous.revision_edited_at.map(dao::to_i64),
					stored_id,
					dao::to_i64(edited_at),
				],
			)?;
			Ok(reverted > 0)
		},
		ChatActionUndo::RemoveReaction { message: ActedMessage { stored_id, .. }, emoji } => {
			let removed = conn.execute(DELETE_REACTION, params![stored_id, emoji])?;
			Ok(removed > 0)
		},
		ChatActionUndo::RestoreReaction { message: ActedMessage { stored_id, .. }, emoji } => {
			let placed = conn.execute(INSERT_REACTION, params![stored_id, emoji])?;
			Ok(placed > 0)
		},
	}
}

/// What the user sees of a refused action, or nothing for an action the user
/// sees no change of, such as a seen mark.
pub fn refusal_of(
	action: &ChatUserAction,
	product_reason: Option<ProductReason>,
) -> Option<NativeChatRefusal> {
	let (message_id, action) = match action {
		ChatUserAction::NewMessage { message_id: Some(message_id), .. } => {
			(message_id, NativeChatRefusedAction::Message)
		},
		ChatUserAction::EditMessage { message_id, .. } => {
			(message_id, NativeChatRefusedAction::Edit)
		},
		ChatUserAction::ReactionPlaced { message_id, .. } |
		ChatUserAction::ReactionRemoved { message_id, .. } => {
			(message_id, NativeChatRefusedAction::Reaction)
		},
		_ => return None,
	};
	Some(NativeChatRefusal {
		message_id: message_id.clone(),
		action,
		reason: product_reason.map(ProductReason::into_text),
	})
}

/// The message at `stored_id` with the order it has now.
pub fn acted_message(conn: &Connection, stored_id: String) -> Result<ActedMessage, ChatStoreError> {
	let order = conn.query_row(
		r#"SELECT order_seq
		   FROM chat_messages
		   WHERE stored_id = ?1"#,
		params![stored_id],
		|row| row.get(0),
	)?;
	Ok(ActedMessage { stored_id, order })
}

/// Whether the store still holds the message an action changed, and not a
/// message it keeps again under the same id.
pub fn still_stored(conn: &Connection, message: &ActedMessage) -> Result<bool, ChatStoreError> {
	let found: i64 = conn.query_row(
		r#"SELECT EXISTS(
		       SELECT 1
		       FROM chat_messages
		       WHERE stored_id = ?1 AND order_seq = ?2
		   )"#,
		params![message.stored_id, message.order],
		|row| row.get(0),
	)?;
	Ok(found != 0)
}

/// [`dao::advance_status`] for the message an action changed, while the store
/// still holds it.
pub fn advance_acted_status(
	conn: &Connection,
	message: &ActedMessage,
	status: ChatMessageStatus,
) -> Result<bool, ChatStoreError> {
	if !still_stored(conn, message)? {
		return Ok(false);
	}
	dao::advance_status(conn, &message.stored_id, status)
}
