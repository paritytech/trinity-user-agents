//! The outbox in the chat database: the messages the user sent that the
//! product does not have yet, kept across restarts until it has them.
//!
//! The rules live in [`crate::host_logic::chat_rooms`]. This module keeps
//! their entries in the store's own transactions, so an entry commits with the
//! change of the user that made it. An entry belongs to the account that was
//! signed in when the user sent the message: only that account reads it and
//! sends it. It also belongs to the room as it was then, who stored its
//! messages and its configuration generation: nothing sends it once the room
//! is bound otherwise. Only the answer to a change already on its way to a
//! message the host still stores settles it then. The outbox of a room
//! goes with the room, and with the chat database that a reset removes.

use core::str::FromStr;
use std::{
	collections::BTreeMap,
	sync::{Arc, OnceLock, Weak},
};

use futures::{StreamExt, future::BoxFuture};
use parity_scale_codec::{DecodeAll, Encode};
use rusqlite::{Connection, Params, Row, params};
use truapi::{
	CancellationToken,
	latest::{
		ChatFeedUpdate, ChatMessageBody, ChatMessageStatus, ChatUserAction,
		ProductChatUserActionRequest,
	},
};

use super::{
	ActedMessage, ChatActionUndo, ChatRoutes, ChatStoreError, OperationError,
	ProductRoomActionAnswer, ProductRoomHub, ProductRoomKey, RoomRow, SqliteChatStore,
	StoredRevision, UserActionOrigin, dao, database, registration, user_actions,
};
use crate::{
	NativeSubscription, ProductId, Spawner,
	host_logic::{
		chat_rooms::{
			ChatOutboxBinding, ChatOutboxEdit, ChatOutboxEntry, ChatOutboxFacts, ChatOutboxFailure,
			ChatOutboxRoute, ChatOutboxState, ChatOutboxStatus, ChatOutboxStep, ChatOutboxUndo,
			ChatRoomStorage, ProductReason, chat_outbox_next, chat_outbox_route,
		},
		session::SessionState,
	},
	unix_time::current_unix_millis,
};

/// The stored code of [`ChatOutboxState::Sending`].
const SENDING: i64 = 0;
/// The stored code of [`ChatOutboxState::Taken`].
const TAKEN: i64 = 1;
/// The stored code of a message the product refused.
const REFUSED: i64 = 2;
/// The stored code of a message the host gave up on.
const GAVE_UP: i64 = 3;
/// The stored code of a message whose room changed its configuration first.
const STALE: i64 = 4;

/// The stored code of [`ChatRoomStorage::Host`].
const HOST_STORAGE: i64 = 0;
/// The stored code of [`ChatRoomStorage::Product`].
const PRODUCT_STORAGE: i64 = 1;

const SELECT_ROWS: &str = r#"
	SELECT seq, chat_key, message_id, sent_at, body, reply_to, edit_body, edited_at,
		reactions, taken_reactions, state, product_reason, refusals, stored_id, stored_order,
		storage, config_generation, previous_revision, in_flight, account
	FROM chat_outbox
"#;
const BY_SEQUENCE: &str = r#"
	ORDER BY seq ASC
"#;

/// A room whose outbox has an action to send.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChatOutboxRoom {
	/// The product of the room.
	pub product_id: ProductId,
	/// The room.
	pub room_id: String,
}

/// The native runtime's binding of its signed-in session to the store.
///
/// Executions can outlive that runtime. The store holds only a weak reference
/// to this binding so those executions cannot keep its outbox open.
pub struct ChatOutboxSession {
	session: Arc<SessionState>,
	store: SqliteChatStore,
	spawner: Spawner,
	_observation: Arc<NativeSubscription>,
	delivery: OnceLock<Arc<NativeSubscription>>,
}

/// The signed-in session that may receive an answer to a room query.
pub fn query_lifetime(
	store: &SqliteChatStore,
) -> Option<(Weak<ChatOutboxSession>, CancellationToken)> {
	let binding = store.lock_routes().outbox_session.as_ref()?.upgrade()?;
	let lifetime = binding.session.lifetime()?;
	Some((Arc::downgrade(&binding), lifetime))
}

impl ChatOutboxSession {
	/// Whether this runtime still owns the store's outbox.
	pub fn is_current(self: &Arc<Self>) -> bool {
		self.store
			.lock_routes()
			.outbox_session
			.as_ref()
			.is_some_and(|owner| owner.ptr_eq(&Arc::downgrade(self)))
	}

	/// Stop the sender when this binding goes away, even if the session lives on.
	pub fn retain_delivery(&self, start: impl FnOnce() -> Arc<NativeSubscription>) {
		self.delivery.get_or_init(start);
	}
}

impl Drop for ChatOutboxSession {
	fn drop(&mut self) {
		let store = self.store.clone();
		self.spawner.spawn(async move { store.refresh_outbox().await });
	}
}

/// The next action of the outbox of a room, with what the core needs to send
/// it and to settle the answer.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatOutboxNext {
	account: [u8; 32],
	/// The entry the action belongs to. A room deleted and declared again
	/// holds new entries, even under the same message ids.
	pub seq: i64,
	/// The action to send.
	pub action: ChatUserAction,
	/// How the action reaches the product.
	pub route: ChatOutboxRoute,
	/// The room as it was when the user acted, and still is. Send the action
	/// under this generation;
	/// [`SqliteChatStore::settle_outbox_action`] settles no answer once the
	/// room is bound otherwise.
	pub binding: ChatOutboxBinding,
	/// Sends of the action in a row that the product did not settle.
	pub refusals: u32,
	/// Timestamp of the edit selected for dispatch, not a later replacement.
	pub edited_at: Option<u64>,
}

/// Whether the selected action reached a Worker call.
///
/// Only a started call can have an ambiguous outcome after cancellation.
#[must_use]
pub enum OutboxDispatch {
	/// The session, room or selected action changed. Read the queue again.
	Changed,
	/// The Worker disconnected before the call started.
	NoWorker,
	/// The call started. Await its answer without blocking store writes.
	Started(BoxFuture<'static, ProductRoomActionAnswer>),
}

/// An entry as the store keeps it.
struct OutboxRow {
	account: [u8; 32],
	seq: i64,
	chat_key: String,
	entry: ChatOutboxEntry,
	/// The message of the entry in a room the host stores.
	stored: Option<ActedMessage>,
	previous: Option<StoredRevision>,
	in_flight: Option<DispatchedChange>,
}

#[derive(Encode, parity_scale_codec::Decode)]
struct DispatchedChange {
	action: ChatUserAction,
	edited_at: Option<u64>,
}

impl OutboxRow {
	/// Write what `step` means for `action`, the change sent with the edit
	/// mark `edited_at`. Answers what the user's view undoes, if anything.
	///
	/// A newer edit back to the sent body goes with it, since the product
	/// then has that body. The row then shows the newer mark, so the
	/// revision is repaired against that mark too.
	fn settle_change(
		&mut self,
		conn: &Connection,
		action: &ChatUserAction,
		edited_at: Option<u64>,
		step: &ChatOutboxStep,
	) -> Result<Option<ChatOutboxUndo>, ChatStoreError> {
		let repeated = match action {
			ChatUserAction::EditMessage { body, .. } => self
				.entry
				.edit
				.as_ref()
				.filter(|edit| edit.body == *body)
				.map(|edit| edit.edited_at),
			_ => None,
		};
		let undo = self.entry.settle(action, step);
		if matches!(step, ChatOutboxStep::Taken { .. } | ChatOutboxStep::GaveUp { .. }) {
			self.advance_revision(conn, action, edited_at, repeated)?;
		}
		Ok(undo)
	}

	fn advance_revision(
		&mut self,
		conn: &Connection,
		action: &ChatUserAction,
		edited_at: Option<u64>,
		repeated: Option<u64>,
	) -> Result<(), ChatStoreError> {
		let ChatUserAction::EditMessage { body, .. } = action else { return Ok(()) };
		if let Some(previous) = &mut self.previous {
			// The preceding SQL body can be a coalesced edit the Worker never saw.
			if let Some(stored) = &self.stored {
				conn.execute(
					r#"
					UPDATE chat_messages
					SET revision_body = ?1, revision_edited_at = ?2
					WHERE stored_id = ?3 AND order_seq = ?4 AND (edited_at = ?5 OR edited_at = ?6)
				"#,
					params![
						previous.body,
						previous.edited_at.map(dao::to_i64),
						stored.stored_id,
						stored.order,
						edited_at.map(dao::to_i64),
						repeated.map(dao::to_i64)
					],
				)?;
			}
			previous.revision_body = Some(core::mem::replace(&mut previous.body, body.encode()));
			previous.revision_edited_at = previous.edited_at;
			previous.edited_at = edited_at;
		}
		Ok(())
	}

	/// Settle a dispatched change as one the product may have applied. Only a
	/// `NewMessage` can go again safely. Answers whether a change was in flight.
	fn give_up_in_flight(&mut self, conn: &Connection) -> Result<bool, ChatStoreError> {
		let Some(change) = self.in_flight.take() else { return Ok(false) };
		let step = ChatOutboxStep::GaveUp { reason: "the sender stopped before the answer" };
		self.settle_change(conn, &change.action, change.edited_at, &step)?;
		Ok(true)
	}
}

/// The columns of an entry before they decode.
struct RawOutboxRow {
	account: [u8; 32],
	seq: i64,
	chat_key: String,
	message_id: String,
	sent_at: i64,
	body: Vec<u8>,
	reply_to: Option<String>,
	edit_body: Option<Vec<u8>>,
	edited_at: Option<i64>,
	reactions: Vec<u8>,
	taken_reactions: Vec<u8>,
	state: i64,
	product_reason: Option<String>,
	refusals: i64,
	stored_id: Option<String>,
	stored_order: Option<i64>,
	storage: i64,
	config_generation: i64,
	previous_revision: Option<Vec<u8>>,
	in_flight: Option<Vec<u8>>,
}

/// The account and runtime at the start of a native write, checked again
/// inside the transaction so a queued write cannot follow an account switch.
#[derive(Clone, Debug)]
pub struct OutboxSender {
	binding: Option<Weak<ChatOutboxSession>>,
	key: Option<[u8; 32]>,
	lifetime: Option<CancellationToken>,
}

impl OutboxSender {
	/// Capture the session of a native write before it waits for the database.
	///
	/// A second login with the same key does not renew a captured sender.
	pub fn capture(store: &SqliteChatStore) -> Self {
		let binding = store.lock_routes().outbox_session.clone();
		let active = binding.as_ref().and_then(Weak::upgrade);
		// Take the lifetime first. A replacement between the two reads
		// cancels it, even if the same account signs in again.
		let lifetime = active.as_ref().and_then(|current| current.session.lifetime());
		let key = active.and_then(|current| current.session.current()).map(|info| info.public_key);
		Self { binding, key, lifetime }
	}

	/// `None` denotes a store without a session provider. A provider that
	/// signed out or stopped is an error, not a different send route.
	pub fn account(&self) -> Result<Option<[u8; 32]>, ChatStoreError> {
		let Some(binding) = &self.binding else { return Ok(None) };
		let active = binding.upgrade().ok_or(OperationError::RouteExpired)?;
		let key = active.session.current().ok_or(OperationError::SessionEnded)?.public_key;
		if !active.is_current() ||
			Some(key) != self.key ||
			self.lifetime.as_ref().is_none_or(CancellationToken::is_cancelled)
		{
			return Err(OperationError::RouteExpired.into());
		}
		Ok(Some(key))
	}
}

/// Read the durable account under the same lifetime as the one-shot route.
///
/// No binding means a one-shot store. A detached or signed-out binding
/// cannot silently change a queued send into a one-shot action.
pub fn account(origin: Option<&UserActionOrigin>) -> Result<Option<[u8; 32]>, OperationError> {
	let Some(origin) = origin else { return Ok(None) };
	let Some(binding) = &origin.outbox else { return Ok(None) };
	let binding = binding.upgrade().ok_or(OperationError::RouteExpired)?;
	let key = binding.session.current().ok_or(OperationError::SessionEnded)?.public_key;
	if !binding.is_current() || !origin.is_current(&binding.store) {
		return Err(OperationError::RouteExpired);
	}
	Ok(Some(key))
}

/// Fold an optimistic host write into its original send, if still pending.
pub fn change(
	origin: Option<&UserActionOrigin>,
	conn: &Connection,
	room: &RoomRow,
	action: &ChatUserAction,
	undo: &ChatActionUndo,
) -> Result<bool, ChatStoreError> {
	let Some((message, _)) = undo.target() else { return Ok(false) };
	let Some(mut row) = select_rows(
		conn,
		const_format::concatcp!(
			SELECT_ROWS,
			r#"WHERE stored_id = ?1 AND stored_order = ?2"#,
			BY_SEQUENCE
		),
		params![message.stored_id, message.order],
	)?
	.pop() else {
		return Ok(false);
	};
	let account = account(origin)?.ok_or(OperationError::SessionEnded)?;
	if row.entry.binding.generation != room.config_generation ||
		row.account != account ||
		matches!(row.entry.state, ChatOutboxState::Failed(_))
	{
		return Err(ChatStoreError::UnknownMessage);
	}
	match (action, undo) {
		(
			ChatUserAction::EditMessage { body, .. },
			ChatActionUndo::RevertEdit { edited_at, previous, .. },
		) => {
			row.previous.get_or_insert_with(|| previous.clone());
			row.entry.edit(body.clone(), *edited_at);
		},
		(ChatUserAction::ReactionPlaced { emoji, .. }, _) => {
			row.entry.place_reaction(emoji);
		},
		(ChatUserAction::ReactionRemoved { emoji, .. }, _) => {
			row.entry.remove_reaction(emoji);
		},
		_ => return Ok(false),
	}
	write_entry(conn, &row)?;
	Ok(true)
}

/// Bind a host send to the exact room generation that accepted it.
pub fn host_message(
	room: &RoomRow,
	stored: &ActedMessage,
	timestamp: u64,
	body: ChatMessageBody,
	reply_to: Option<String>,
) -> ChatOutboxEntry {
	let binding =
		ChatOutboxBinding { storage: ChatRoomStorage::Host, generation: room.config_generation };
	ChatOutboxEntry::new(stored.stored_id.clone(), binding, timestamp, body, reply_to)
}

/// The explicit choices the user can make for a failed send.
pub enum FailureAction {
	/// Try the same id again after giving up.
	Retry,
	/// Copy stale text under a new id and binding.
	SendAsNew,
	/// Stop showing the failed send.
	Discard,
}

/// User input in an open product window. A toggle reads and changes its
/// entry in the same transaction, even when the screen is a frame behind.
pub enum WindowInput {
	/// A new message with the id and time chosen by the host.
	Message { text: String, reply_to: Option<String>, missing_quote: bool },
	/// The newest text of a message that might still be pending.
	Edit(String, String),
	/// A tap on a reaction to a message.
	Toggle(String, String),
}

impl WindowInput {
	/// Queue a product-window action only under its original session, owner
	/// and generation. False sends a non-pending change to the window instead.
	pub async fn queue(
		self,
		store: &SqliteChatStore,
		key: ProductRoomKey,
		generation: u32,
		hub: Arc<ProductRoomHub>,
		closed: CancellationToken,
	) -> Result<bool, ChatStoreError> {
		let sender = OutboxSender::capture(store);
		let input = self;
		if sender.binding.is_none() {
			return Ok(false);
		}
		store
			.write(move |conn| {
				let account = sender.account()?.ok_or(OperationError::SessionEnded)?;
				let room = dao::load_room(conn, &key.product_id, &key.room_id)?
					.ok_or(ChatStoreError::UnknownRoom)?;
				if hub.ended() ||
					closed.is_cancelled() ||
					room.config_generation != generation ||
					!dao::room_config(&room).product_source
				{
					return Err(OperationError::RouteExpired.into());
				}
				let edit = matches!(input, WindowInput::Edit(..));
				match input {
					WindowInput::Message { text, reply_to, missing_quote } => {
						if missing_quote &&
							let Some(id) = &reply_to &&
							load_entry(conn, &account, &room.chat_key, id)?.is_none()
						{
							return Err(ChatStoreError::UnknownMessage);
						}
						let binding =
							ChatOutboxBinding { storage: ChatRoomStorage::Product, generation };
						let entry = ChatOutboxEntry::new(
							dao::new_message_id(),
							binding,
							current_unix_millis(),
							ChatMessageBody::Text { text },
							reply_to,
						);
						insert_entry(conn, &account, &room.chat_key, &entry, None)?;
					},
					WindowInput::Edit(id, text) | WindowInput::Toggle(id, text) => {
						let Some(mut row) = load_entry(conn, &account, &room.chat_key, &id)? else {
							return Ok(false);
						};
						if row.entry.binding.generation != generation ||
							matches!(row.entry.state, ChatOutboxState::Failed(_))
						{
							return Err(ChatStoreError::UnknownMessage);
						}
						if edit {
							row.entry.edit(ChatMessageBody::Text { text }, current_unix_millis());
						} else if !row.entry.remove_reaction(&text) {
							row.entry.reactions.clear();
							row.entry.place_reaction(&text);
						}
						write_entry(conn, &row)?;
					},
				}
				database::bump_revision(conn)?;
				Ok(true)
			})
			.await
	}
}

impl SqliteChatStore {
	/// Show only the outbox of the account signed in on `session`.
	///
	/// Refresh open screens on session changes. Dropping the returned binding
	/// detaches this session even if an execution still holds the runtime.
	#[must_use = "dropping the binding detaches the outbox"]
	pub fn bind_outbox(
		&self,
		session: Arc<SessionState>,
		spawner: &Spawner,
	) -> Arc<ChatOutboxSession> {
		let mut routes = self.lock_routes();
		let owns_store = match &routes.owner {
			Some(owner) => {
				self.worker_owner == Some(owner.id) && Arc::ptr_eq(&owner.session, &session)
			},
			None => self.worker_owner.is_none(),
		};
		if owns_store &&
			let Some(binding) = routes.outbox_session.as_ref().and_then(Weak::upgrade) &&
			Arc::ptr_eq(&binding.session, &session)
		{
			return binding;
		}
		let mut changes = session.subscribe();
		let store = self.clone();
		let binding = Arc::new(ChatOutboxSession {
			session,
			store: self.clone(),
			spawner: spawner.clone(),
			delivery: OnceLock::new(),
			_observation: spawner.spawn_observation(async move {
				while changes.next().await.is_some() {
					store.refresh_outbox().await;
				}
			}),
		});
		if owns_store {
			routes.outbox_session = Some(Arc::downgrade(&binding));
		}
		binding
	}

	async fn refresh_outbox(&self) {
		if let Err(error) = self.write(database::bump_revision).await {
			tracing::warn!(?error, "could not refresh chat after an account change");
		}
	}

	/// Initial snapshot and one wake per committed change, including retries
	/// and account changes. Reading the next action does not itself wake it.
	pub fn outbox_changes(&self) -> futures::stream::BoxStream<'static, ()> {
		let mut previous = None;
		self.observe_revisions()
			.filter_map(move |result| {
				let changed =
					result.ok().filter(|revision| previous.replace(*revision) != Some(*revision));
				futures::future::ready(changed.map(|_| ()))
			})
			.boxed()
	}

	/// The root account public key of the signed-in session, or `None` while
	/// no runtime that installed the store has one.
	pub fn signed_in_account(&self) -> Option<[u8; 32]> {
		let installed = self.bound_outbox(&self.lock_routes())?;
		Some(installed.session.current()?.public_key)
	}

	fn bound_outbox(&self, routes: &ChatRoutes) -> Option<Arc<ChatOutboxSession>> {
		if let Some(owner) = self.worker_owner &&
			routes.owner.as_ref()?.id != owner
		{
			return None;
		}
		routes.outbox_session.as_ref()?.upgrade()
	}

	/// The outbox of `room_id` of `product_id` for `account`, oldest first:
	/// what a view of the room shows of the user's messages while the product
	/// does not have them or their latest changes. Empty for an unknown room.
	///
	/// `account` is the root account public key of the signed-in session.
	pub async fn outbox(
		&self,
		account: &[u8; 32],
		product_id: &ProductId,
		room_id: &str,
	) -> Result<Vec<ChatOutboxEntry>, ChatStoreError> {
		let account = *account;
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.read(move |conn| {
			let Some(room) = dao::load_room(conn, &product, &room_id)? else {
				return Ok(Vec::new());
			};
			let rows = room_rows(conn, &account, &room.chat_key)?;
			Ok(rows.into_iter().map(|row| row.entry).collect())
		})
		.await
	}

	/// The rooms whose outbox has an action of `account` to send, so the core
	/// sends them again when it starts or when that account signs in.
	pub async fn outbox_rooms(
		&self,
		account: &[u8; 32],
	) -> Result<Vec<ChatOutboxRoom>, ChatStoreError> {
		let account = *account;
		self.read(move |conn| {
			let mut statement = conn.prepare(
				r#"
					SELECT DISTINCT r.product_id, r.room_id
					FROM chat_outbox o
					JOIN chat_rooms r ON r.chat_key = o.chat_key
					WHERE o.account = ?1 AND o.state IN (?2, ?3)
					ORDER BY r.product_id, r.room_id
				"#,
			)?;
			let rows = statement
				.query_map(params![account.as_slice(), SENDING, TAKEN], |row| {
					Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
				})?
				.collect::<Result<Vec<_>, _>>()?;
			rows.into_iter()
				.map(|(product_id, room_id)| match ProductId::from_str(&product_id) {
					Ok(product_id) => Ok(ChatOutboxRoom { product_id, room_id }),
					Err(error) => Err(ChatStoreError::InvalidData {
						reason: format!("stored product id {product_id:?}: {error}"),
					}),
				})
				.collect()
		})
		.await
	}

	/// The next action of `account` in the outbox of `room_id` of
	/// `product_id`, or `None` when nothing waits. An entry with nothing left
	/// to send, or whose route drops it, goes here. An entry of the room as it
	/// was bound before a configuration change becomes stale here and sends
	/// nothing.
	///
	/// Ask again only once the answer to the previous action of the room is
	/// settled: an entry with nothing left to send may still wait for that
	/// answer.
	pub async fn outbox_next(
		&self,
		account: &[u8; 32],
		product_id: &ProductId,
		room_id: &str,
	) -> Result<Option<ChatOutboxNext>, ChatStoreError> {
		let _dispatch = self.user_action_order.lock().await;
		let store = self.clone();
		let account = *account;
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let read = move |conn: &Connection| {
			let mut recovered = Vec::new();
			// A committed room change or deletion can remove a claimed entry.
			// Sequence numbers are never reused, so its proof is no longer needed.
			let claims: Vec<i64> = store
				.shared
				.undispatched
				.lock()
				.expect("chat claims mutex poisoned")
				.iter()
				.copied()
				.collect();
			for seq in claims {
				let kept: bool = conn.query_row(
					r#"SELECT EXISTS(SELECT 1 FROM chat_outbox WHERE seq = ?1)"#,
					params![seq],
					|row| row.get(0),
				)?;
				if !kept {
					recovered.push(seq);
				}
			}
			let Some(room) = dao::load_room(conn, &product, &room_id)? else {
				return Ok((None, recovered));
			};
			let current = ChatOutboxBinding {
				storage: ChatRoomStorage::from(&dao::room_config(&room)),
				generation: room.config_generation,
			};
			for mut row in room_rows(conn, &account, &room.chat_key)? {
				// Cancellation can drop the claim future after the write commits
				// but before dispatch. Only this process can prove it did not send.
				if store
					.shared
					.undispatched
					.lock()
					.expect("chat claims mutex poisoned")
					.contains(&row.seq)
				{
					recovered.push(row.seq);
					if row.in_flight.take().is_some() {
						write_entry(conn, &row)?;
					}
				}
				// A crash or takeover cut a change off after dispatch. Only a
				// NewMessage has an idempotent retry contract.
				if row.give_up_in_flight(conn)? {
					write_entry(conn, &row)?;
					database::bump_revision(conn)?;
				}
				if row.entry.is_done() {
					remove_entry(conn, row.seq)?;
					database::bump_revision(conn)?;
				}
			}
			loop {
				let rows = room_rows(conn, &account, &room.chat_key)?;
				let entries: Vec<ChatOutboxEntry> =
					rows.iter().map(|row| row.entry.clone()).collect();
				let Some(index) = chat_outbox_next(&entries) else {
					return Ok((None, recovered));
				};
				let row = rows.into_iter().nth(index).expect("the next entry is a row");
				let action =
					row.entry.next_action().expect("the next entry of an outbox has an action");
				let stored = match &row.stored {
					Some(message) => user_actions::still_stored(conn, message)?,
					None => false,
				};
				let facts = ChatOutboxFacts {
					room: current,
					registered: store.active_registration(&product, &room),
					stored,
				};
				let route = chat_outbox_route(row.entry.binding, facts);
				match route {
					ChatOutboxRoute::Send | ChatOutboxRoute::AwaitRegistration => {
						let next = ChatOutboxNext {
							account,
							seq: row.seq,
							action,
							route,
							binding: row.entry.binding,
							refusals: row.entry.refusals,
							edited_at: row.entry.edit.as_ref().map(|edit| edit.edited_at),
						};
						return Ok((Some(next), recovered));
					},
					ChatOutboxRoute::Drop => remove_entry(conn, row.seq)?,
					ChatOutboxRoute::Stale => make_stale(conn, &room, row)?,
				}
				database::bump_revision(conn)?;
			}
		};
		let (next, recovered) = self.write(read).await?;
		// A rollback must not lose the proof that a change never left this process.
		if !recovered.is_empty() {
			let mut claims = self.shared.undispatched.lock().expect("chat claims mutex poisoned");
			for seq in recovered {
				claims.remove(&seq);
			}
		}
		Ok(next)
	}

	/// Stop waiting for a new-message answer once a receipt settles the send
	/// or a room change retires it. An edit to the pending text does neither.
	pub async fn wait_for_send_end(&self, seq: i64) -> Result<(), ChatStoreError> {
		let mut changes = self.outbox_changes();
		while changes.next().await.is_some() {
			let waiting = self
				.read(move |conn| {
					Ok(load_entry_at(conn, seq)?
						.is_some_and(|row| matches!(row.entry.state, ChatOutboxState::Sending)))
				})
				.await?;
			if !waiting {
				break;
			}
		}
		Ok(())
	}

	/// Claim an action and start its Worker call in order with room changes.
	///
	/// `send` selects a live Worker and returns its lazy call, or `None` if
	/// disconnected. Neither selection nor the first poll may reenter the store.
	/// A database error starts no call. Only the answer waits outside the lock.
	pub async fn start_outbox_action(
		&self,
		room: &ChatOutboxRoom,
		next: &ChatOutboxNext,
		session: &CancellationToken,
		send: impl FnOnce(
			Option<u64>,
			ProductChatUserActionRequest,
			CancellationToken,
		) -> Option<BoxFuture<'static, ProductRoomActionAnswer>>,
	) -> Result<OutboxDispatch, ChatStoreError> {
		let _order = self.user_action_order.lock().await;
		if session.is_cancelled() || !self.claim_outbox_action(room.clone(), next.clone()).await? {
			return Ok(OutboxDispatch::Changed);
		}
		let routes = self.lock_routes();
		let Some(binding) = self.bound_outbox(&routes) else {
			return Ok(OutboxDispatch::Changed);
		};
		if binding.session.current().is_none_or(|info| info.public_key != next.account) ||
			session.is_cancelled()
		{
			return Ok(OutboxDispatch::Changed);
		}
		let request = ProductChatUserActionRequest {
			room_id: room.room_id.clone(),
			action: next.action.clone(),
		};
		let connection = routes.owner.as_ref().and_then(|owner| match next.binding.storage {
			ChatRoomStorage::Host => {
				let registration = owner.rooms.get(&room.product_id)?.get(&room.room_id)?;
				*registration.worker.borrow()
			},
			ChatRoomStorage::Product => {
				owner.preferred_worker(&room.product_id, &room.room_id, next.binding.generation)
			},
		});
		let Some(call) = send(connection, request, session.clone()) else {
			return Ok(OutboxDispatch::NoWorker);
		};
		self.shared
			.undispatched
			.lock()
			.expect("chat claims mutex poisoned")
			.remove(&next.seq);
		Ok(OutboxDispatch::Started(registration::poll_start(call)))
	}

	fn active_registration(&self, product: &ProductId, room: &RoomRow) -> bool {
		let routes = self.lock_routes();
		let Some(owner) = routes.owner.as_ref() else { return false };
		owner.id == room.user_actions_owner &&
			owner.rooms.get(product).and_then(|rooms| rooms.get(&room.room_id)).is_some_and(
				|registration| registration.config_generation == room.config_generation,
			)
	}

	/// Verify the selected action immediately before dispatch. A non-idempotent
	/// change must not be sent again after a crash with no recorded answer.
	async fn claim_outbox_action(
		&self,
		room: ChatOutboxRoom,
		next: ChatOutboxNext,
	) -> Result<bool, ChatStoreError> {
		let store = self.clone();
		self.write(move |conn| {
			let product = room.product_id;
			let Some(room) = dao::load_room(conn, &product, &room.room_id)? else {
				return Ok(false);
			};
			let Some(mut row) = load_entry_at(conn, next.seq)? else { return Ok(false) };
			let stored = match &row.stored {
				Some(message) => user_actions::still_stored(conn, message)?,
				None => false,
			};
			let facts = ChatOutboxFacts {
				room: ChatOutboxBinding {
					storage: ChatRoomStorage::from(&dao::room_config(&room)),
					generation: room.config_generation,
				},
				registered: store.active_registration(&product, &room),
				stored,
			};
			if store.signed_in_account() != Some(next.account) ||
				row.account != next.account ||
				row.chat_key != room.chat_key ||
				row.entry.binding != next.binding ||
				chat_outbox_route(next.binding, facts) != ChatOutboxRoute::Send ||
				row.in_flight.is_some() ||
				row.entry.refusals != next.refusals ||
				row.entry.edit.as_ref().map(|edit| edit.edited_at) != next.edited_at ||
				row.entry.next_action().as_ref() != Some(&next.action)
			{
				return Ok(false);
			}
			if !matches!(next.action, ChatUserAction::NewMessage { .. }) {
				row.in_flight =
					Some(DispatchedChange { action: next.action, edited_at: next.edited_at });
				write_entry(conn, &row)?;
				store
					.shared
					.undispatched
					.lock()
					.expect("chat claims mutex poisoned")
					.insert(next.seq);
			}
			Ok(true)
		})
		.await
	}

	/// Keep a message `account` wrote now in a room the product keeps in the
	/// outbox, under an id the store chooses. The product gets it from there,
	/// under that id and time; the host stores no copy of it.
	///
	/// Fails with `UnknownRoom` for an unknown room, and with `InvalidData`
	/// for a room the host stores.
	pub async fn enqueue_product_message(
		&self,
		account: &[u8; 32],
		product_id: &ProductId,
		room_id: &str,
		body: ChatMessageBody,
		reply_to: Option<String>,
	) -> Result<ChatOutboxEntry, ChatStoreError> {
		let account = *account;
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.write(move |conn| {
			let room =
				dao::load_room(conn, &product, &room_id)?.ok_or(ChatStoreError::UnknownRoom)?;
			if ChatRoomStorage::from(&dao::room_config(&room)) != ChatRoomStorage::Product {
				return Err(ChatStoreError::InvalidData {
					reason: "the host stores the messages of this room".into(),
				});
			}
			let binding = ChatOutboxBinding {
				storage: ChatRoomStorage::Product,
				generation: room.config_generation,
			};
			let entry = ChatOutboxEntry::new(
				dao::new_message_id(),
				binding,
				current_unix_millis(),
				body,
				reply_to,
			);
			insert_entry(conn, &account, &room.chat_key, &entry, None)?;
			database::bump_revision(conn)?;
			Ok(entry)
		})
		.await
	}

	/// Keep `body` as the newest edit of a message of `account` that the
	/// outbox of a room the product keeps holds. Answers whether the outbox
	/// holds the message; when it does not, the edit takes the room's usual
	/// way.
	pub async fn edit_outbox_message(
		&self,
		account: &[u8; 32],
		product_id: &ProductId,
		room_id: &str,
		message_id: &str,
		body: ChatMessageBody,
		edited_at: u64,
	) -> Result<bool, ChatStoreError> {
		self.change_product_outbox(account, product_id, room_id, message_id, move |entry| {
			entry.edit(body, edited_at);
			true
		})
		.await
	}

	/// Place the reaction `emoji` of the user on a message of `account` that
	/// the outbox of a room the product keeps holds. Answers whether the
	/// outbox holds the message; when it does not, the reaction takes the
	/// room's usual way.
	pub async fn place_outbox_reaction(
		&self,
		account: &[u8; 32],
		product_id: &ProductId,
		room_id: &str,
		message_id: &str,
		emoji: &str,
	) -> Result<bool, ChatStoreError> {
		let emoji = emoji.to_owned();
		self.change_product_outbox(account, product_id, room_id, message_id, move |entry| {
			entry.place_reaction(&emoji)
		})
		.await
	}

	/// Remove the reaction `emoji` of the user from a message of `account`
	/// that the outbox of a room the product keeps holds. Answers whether the
	/// outbox holds the message; when it does not, the removal takes the
	/// room's usual way.
	pub async fn remove_outbox_reaction(
		&self,
		account: &[u8; 32],
		product_id: &ProductId,
		room_id: &str,
		message_id: &str,
		emoji: &str,
	) -> Result<bool, ChatStoreError> {
		let emoji = emoji.to_owned();
		self.change_product_outbox(account, product_id, room_id, message_id, move |entry| {
			entry.remove_reaction(&emoji)
		})
		.await
	}

	/// Apply the user's choice only if the same account still owns the failure.
	pub async fn act_on_failure(
		&self,
		product: ProductId,
		room_id: String,
		message_id: String,
		action: FailureAction,
	) -> Result<bool, ChatStoreError> {
		let sender = OutboxSender::capture(self);
		self.write(move |conn| {
			let Ok(Some(account)) = sender.account() else {
				return Ok(false);
			};
			let Some(room) = dao::load_room(conn, &product, &room_id)? else {
				return Ok(false);
			};
			let Some(mut row) = load_entry(conn, &account, &room.chat_key, &message_id)? else {
				return Ok(false);
			};
			let ChatOutboxState::Failed(failure) = &row.entry.state else {
				return Ok(false);
			};
			let binding = ChatOutboxBinding {
				storage: ChatRoomStorage::from(&dao::room_config(&room)),
				generation: room.config_generation,
			};
			match action {
				FailureAction::Retry => {
					if !row.entry.retry() {
						return Ok(false);
					}
					if let Some(stored) = &row.stored &&
						conn.execute(
							r#"
							UPDATE chat_messages
							SET status = ?1
							WHERE stored_id = ?2 AND order_seq = ?3 AND status = ?4
						"#,
							params![
								dao::status_code(ChatMessageStatus::Preparing),
								stored.stored_id,
								stored.order,
								dao::status_code(ChatMessageStatus::Failed)
							],
						)? == 0
					{
						return Ok(false);
					}
					write_entry(conn, &row)?;
				},
				FailureAction::SendAsNew => {
					if !matches!(failure, ChatOutboxFailure::Stale) {
						return Ok(false);
					}
					if let Some(stored) = &row.stored &&
						let Some(message) =
							dao::load_message_row(conn, &room.chat_key, &stored.stored_id)? &&
						(message.order_seq != stored.order ||
							message.status != dao::status_code(ChatMessageStatus::Failed))
					{
						return Ok(false);
					}
					let body = row.entry.pending_message().body;
					if !matches!(body, ChatMessageBody::Text { .. }) {
						return Ok(false);
					}
					let entry = ChatOutboxEntry::new(
						dao::new_message_id(),
						binding,
						current_unix_millis(),
						body,
						None,
					);
					let stored = match binding.storage {
						ChatRoomStorage::Product => None,
						ChatRoomStorage::Host => {
							let order = user_actions::insert_user_message(
								conn,
								&room,
								&entry.message_id,
								entry.sent_at,
								&entry.body,
								ChatMessageStatus::Preparing,
								None,
							)?;
							Some(ActedMessage { stored_id: entry.message_id.clone(), order })
						},
					};
					insert_entry(conn, &account, &room.chat_key, &entry, stored.as_ref())?;
					discard_failure(conn, &row)?;
				},
				FailureAction::Discard => discard_failure(conn, &row)?,
			}
			database::bump_revision(conn)?;
			Ok(true)
		})
		.await
	}

	/// Write what `step` means for `sent`, the action [`Self::outbox_next`]
	/// gave for `room_id` of `product_id`. Answers the change of the user
	/// that a view of a room the product keeps undoes, if any.
	///
	/// An answer once the entry is bound otherwise than `sent` changes
	/// nothing, and neither does one for an entry the outbox no longer holds.
	/// An answer once only the room is bound otherwise settles just the change
	/// `sent` started, on the message the host still stores; the entry is
	/// then stale, and nothing sends it again. In a room the host stores, the
	/// stored message moves to `Sent` once the product has it and to `Failed`
	/// when it cannot go, and a refused change is undone there too. A refusal
	/// that changed what the user sees reaches the open room.
	pub async fn settle_outbox_action(
		&self,
		product_id: &ProductId,
		room_id: &str,
		sent: ChatOutboxNext,
		step: ChatOutboxStep,
		session: &CancellationToken,
	) -> Result<Option<ChatOutboxUndo>, ChatStoreError> {
		let product = product_id.clone();
		let target_room = room_id.to_owned();
		let account = sent.account;
		let _order = self.user_action_order.lock().await;
		let (undo, refusal, update) = self
			.write(move |conn| {
				let Some(room) = dao::load_room(conn, &product, &target_room)? else {
					return Ok((None, None, None));
				};
				let current = ChatOutboxBinding {
					storage: ChatRoomStorage::from(&dao::room_config(&room)),
					generation: room.config_generation,
				};
				let Some(mut row) = load_entry_at(conn, sent.seq)? else {
					return Ok((None, None, None));
				};
				let action = &sent.action;
				// The room changed after the call started. Only the answer to
				// that exact change settles it; nothing goes on the new terms.
				let retired = current != sent.binding;
				let answered = row.in_flight.as_ref().is_some_and(|change| {
					change.action == sent.action && change.edited_at == sent.edited_at
				});
				if (retired && !answered) ||
					account != row.account ||
					(matches!(action, ChatUserAction::NewMessage { .. }) &&
						!matches!(row.entry.state, ChatOutboxState::Sending)) ||
					row.entry.binding != sent.binding ||
					row.chat_key != room.chat_key ||
					outbox_message_id(action) != Some(row.entry.message_id.as_str())
				{
					return Ok((None, None, None));
				}
				if matches!(step, ChatOutboxStep::Dropped) {
					remove_entry(conn, row.seq)?;
					database::bump_revision(conn)?;
					return Ok((None, None, None));
				}
				let failed_before = matches!(row.entry.state, ChatOutboxState::Failed(_));
				row.in_flight = None;
				let update = if !retired && current.storage == ChatRoomStorage::Product {
					accepted_update(&sent, &step)
				} else {
					None
				};
				let edited_at = row.entry.edit.as_ref().map(|edit| edit.edited_at);
				let undo = row.settle_change(conn, action, sent.edited_at, &step)?;
				if let Some(stored) = &row.stored &&
					user_actions::still_stored(conn, stored)?
				{
					settle_stored(conn, stored, action, &step, undo.as_ref())?;
					if let Some(ChatOutboxUndo::Edit { .. }) = &undo &&
						let Some(previous) = row.previous.take() &&
						let Some(edited_at) = edited_at &&
						let ChatUserAction::EditMessage { body, .. } = action
					{
						user_actions::undo_user_action(
							conn,
							ChatActionUndo::RevertEdit {
								message: stored.clone(),
								body: body.encode(),
								edited_at,
								previous,
							},
						)?;
					}
					if row.entry.edit.is_none() {
						row.previous = None;
					}
				}
				let refused_now = !failed_before &&
					matches!(
						row.entry.state,
						ChatOutboxState::Failed(ChatOutboxFailure::Refused { .. })
					);
				if retired {
					make_stale(conn, &room, row)?;
				} else if row.entry.is_done() {
					remove_entry(conn, row.seq)?;
				} else {
					write_entry(conn, &row)?;
				}
				if retired || !matches!(step, ChatOutboxStep::Retry { .. }) {
					database::bump_revision(conn)?;
				}
				let refusal = match &step {
					ChatOutboxStep::Refused { product_reason, .. }
						if refused_now || undo.is_some() =>
					{
						user_actions::refusal_of(action, product_reason.clone())
					},
					_ => None,
				};
				Ok((undo, refusal, update))
			})
			.await?;
		// A fresh window of the same account may already show the durable
		// send. Only its committed state crosses logins, never a refusal notice.
		let hub = self.product_rooms();
		if let Some(update) = update &&
			self.signed_in_account() == Some(account)
		{
			hub.publish_feed(
				&ProductRoomKey { product_id: product_id.clone(), room_id: room_id.to_owned() },
				update,
			);
		}
		if session.is_cancelled() || hub.ended() {
			return Ok(None);
		}
		if let Some(refusal) = refusal {
			self.shared.publish_refusal(product_id, room_id, refusal);
		}
		Ok(undo)
	}

	/// Apply `change` to the entry of `message_id` of `account` in the outbox
	/// of a room the product keeps. Answers whether the outbox holds the
	/// message.
	async fn change_product_outbox<F>(
		&self,
		account: &[u8; 32],
		product_id: &ProductId,
		room_id: &str,
		message_id: &str,
		change: F,
	) -> Result<bool, ChatStoreError>
	where
		F: FnOnce(&mut ChatOutboxEntry) -> bool + Send + 'static,
	{
		let account = *account;
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let message_id = message_id.to_owned();
		self.write(move |conn| {
			let Some(room) = dao::load_room(conn, &product, &room_id)? else {
				return Ok(false);
			};
			if ChatRoomStorage::from(&dao::room_config(&room)) != ChatRoomStorage::Product {
				return Ok(false);
			}
			let Some(mut row) = load_entry(conn, &account, &room.chat_key, &message_id)? else {
				return Ok(false);
			};
			if change(&mut row.entry) {
				write_entry(conn, &row)?;
				database::bump_revision(conn)?;
			}
			Ok(true)
		})
		.await
	}
}

/// Retire old work in the same transaction as a configuration change, even
/// if no account is active or the previous Worker is still answering.
///
/// A change that never left this process is undone with the ones queued
/// after it, so the stored message shows only what the product may have. A
/// change whose call started on a message the host still stores keeps its
/// entry: its answer settles it with [`SqliteChatStore::settle_outbox_action`],
/// or the next [`SqliteChatStore::outbox_next`] does as if the product took it
/// once no sender waits for that answer. Otherwise a started change stays as
/// if the product took it.
pub fn retire_generation(
	store: &SqliteChatStore,
	conn: &Connection,
	room: &RoomRow,
) -> Result<(), ChatStoreError> {
	for mut row in select_rows(
		conn,
		const_format::concatcp!(
			SELECT_ROWS,
			r#"WHERE chat_key = ?1 AND config_generation != ?2"#,
			BY_SEQUENCE
		),
		params![room.chat_key, room.config_generation],
	)? {
		let undispatched = store
			.shared
			.undispatched
			.lock()
			.expect("chat claims mutex poisoned")
			.contains(&row.seq);
		if undispatched {
			row.in_flight = None;
		} else if row.in_flight.is_some() &&
			let Some(stored) = &row.stored &&
			user_actions::still_stored(conn, stored)?
		{
			continue;
		} else {
			row.give_up_in_flight(conn)?;
		}
		make_stale(conn, room, row)?;
	}
	Ok(())
}

fn make_stale(conn: &Connection, room: &RoomRow, mut row: OutboxRow) -> Result<(), ChatStoreError> {
	if matches!(row.entry.state, ChatOutboxState::Taken) &&
		let Some(stored) = &row.stored
	{
		undo_unsent_changes(conn, &row, stored)?;
	}
	row.entry.make_stale();
	if row.entry.is_done() {
		return remove_entry(conn, row.seq);
	}
	if matches!(row.entry.state, ChatOutboxState::Failed(ChatOutboxFailure::GaveUp)) {
		row.entry.state = ChatOutboxState::Failed(ChatOutboxFailure::Stale);
	}
	if let Some(stored) = &row.stored &&
		user_actions::still_stored(conn, stored)?
	{
		user_actions::advance_acted_status(conn, stored, ChatMessageStatus::Failed)?;
	} else if !dao::room_config(room).product_source &&
		!dao::message_exists(conn, &row.entry.message_id)?
	{
		let message = row.entry.pending_message();
		let order = user_actions::insert_user_message(
			conn,
			room,
			&message.message_id,
			message.timestamp,
			&message.body,
			ChatMessageStatus::Failed,
			None,
		)?;
		row.stored = Some(ActedMessage { stored_id: message.message_id, order });
	} else {
		row.stored = None;
	}
	write_entry(conn, &row)
}

/// Return the stored message of a taken entry to what the product has: the
/// last accepted body and revision, and the user's reactions it took. A
/// newer edit mark, such as one from the product's feed, stays.
fn undo_unsent_changes(
	conn: &Connection,
	row: &OutboxRow,
	stored: &ActedMessage,
) -> Result<(), ChatStoreError> {
	let entry = &row.entry;
	if let Some(edit) = &entry.edit &&
		let Some(previous) = &row.previous
	{
		user_actions::undo_user_action(
			conn,
			ChatActionUndo::RevertEdit {
				message: stored.clone(),
				body: edit.body.encode(),
				edited_at: edit.edited_at,
				previous: previous.clone(),
			},
		)?;
	}
	for emoji in entry.reactions.iter().filter(|emoji| !entry.taken_reactions.contains(emoji)) {
		let undo = ChatActionUndo::RemoveReaction { message: stored.clone(), emoji: emoji.clone() };
		user_actions::undo_user_action(conn, undo)?;
	}
	for emoji in entry.taken_reactions.iter().filter(|emoji| !entry.reactions.contains(emoji)) {
		let undo =
			ChatActionUndo::RestoreReaction { message: stored.clone(), emoji: emoji.clone() };
		user_actions::undo_user_action(conn, undo)?;
	}
	Ok(())
}

fn accepted_update(sent: &ChatOutboxNext, step: &ChatOutboxStep) -> Option<ChatFeedUpdate> {
	let ChatOutboxStep::Taken { created } = step else { return None };
	match &sent.action {
		ChatUserAction::NewMessage { .. } => created.as_deref().cloned().map(ChatFeedUpdate::New),
		ChatUserAction::EditMessage { message_id, body } => Some(ChatFeedUpdate::Edited {
			message_id: message_id.clone(),
			body: body.clone(),
			edited_at: sent.edited_at?,
		}),
		ChatUserAction::ReactionPlaced { message_id, emoji } => {
			Some(ChatFeedUpdate::ReactionPlaced {
				message_id: message_id.clone(),
				participant_id: "user".into(),
				emoji: emoji.clone(),
			})
		},
		ChatUserAction::ReactionRemoved { message_id, emoji } => {
			Some(ChatFeedUpdate::ReactionRemoved {
				message_id: message_id.clone(),
				participant_id: "user".into(),
				emoji: emoji.clone(),
			})
		},
		_ => None,
	}
}

/// A delivery receipt is stronger than a missing answer. Keep later changes
/// queued, but never send this message again or let a late refusal undo it.
pub fn receipt(
	conn: &Connection,
	room: &RoomRow,
	sender: &OutboxSender,
	update: &ChatFeedUpdate,
) -> Result<Option<ChatFeedUpdate>, ChatStoreError> {
	let ChatFeedUpdate::StatusChanged { message_id, status } = update else { return Ok(None) };
	if !matches!(status, ChatMessageStatus::Delivered | ChatMessageStatus::Read) {
		return Ok(None);
	}
	let candidate = if dao::room_config(room).product_source {
		let Some(account) = sender.account()? else { return Ok(None) };
		load_entry(conn, &account, &room.chat_key, message_id)?
	} else {
		select_rows(
			conn,
			const_format::concatcp!(
				SELECT_ROWS,
				r#"WHERE chat_key = ?1 AND message_id = ?2"#,
				BY_SEQUENCE
			),
			params![room.chat_key, message_id],
		)?
		.pop()
	};
	let Some(mut row) = candidate else {
		return Ok(None);
	};
	if let Some(stored) = &row.stored &&
		!user_actions::still_stored(conn, stored)?
	{
		return Ok(None);
	}
	if row.entry.binding.generation != room.config_generation ||
		matches!(row.entry.state, ChatOutboxState::Taken)
	{
		return Ok(None);
	}
	row.entry.state = ChatOutboxState::Taken;
	row.entry.refusals = 0;
	let created = if row.entry.binding.storage == ChatRoomStorage::Product {
		let mut message = row.entry.pending_message();
		message.body = row.entry.body.clone();
		message.edited_at = None;
		message.reactions.clear();
		message.status = *status;
		Some(ChatFeedUpdate::New(message))
	} else {
		None
	};
	if row.entry.is_done() {
		remove_entry(conn, row.seq)?;
	} else {
		write_entry(conn, &row)?;
	}
	database::bump_revision(conn)?;
	Ok(created)
}

fn discard_failure(conn: &Connection, row: &OutboxRow) -> Result<(), ChatStoreError> {
	remove_entry(conn, row.seq)?;
	if let Some(stored) = &row.stored {
		conn.execute(
			r#"
				DELETE FROM chat_messages
				WHERE stored_id = ?1 AND order_seq = ?2 AND status = ?3
			"#,
			params![stored.stored_id, stored.order, dao::status_code(ChatMessageStatus::Failed)],
		)?;
	}
	Ok(())
}

/// Keep `entry` of `account` in the outbox of the room at `chat_key`, after
/// every entry already there. `stored` names its message in a room the host
/// stores.
pub fn insert_entry(
	conn: &Connection,
	account: &[u8; 32],
	chat_key: &str,
	entry: &ChatOutboxEntry,
	stored: Option<&ActedMessage>,
) -> Result<(), ChatStoreError> {
	let (state, product_reason) = state_columns(&entry.state);
	let (edit_body, edited_at) = edit_columns(entry.edit.as_ref());
	conn.execute(
		r#"
			INSERT INTO chat_outbox (
				account, chat_key, message_id, sent_at, body, reply_to, edit_body, edited_at,
				reactions, taken_reactions, state, product_reason, refusals, stored_id, stored_order,
				storage, config_generation
			)
			VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
		"#,
		params![
			account.as_slice(),
			chat_key,
			entry.message_id,
			dao::to_i64(entry.sent_at),
			entry.body.encode(),
			entry.reply_to,
			edit_body,
			edited_at,
			entry.reactions.encode(),
			entry.taken_reactions.encode(),
			state,
			product_reason,
			i64::from(entry.refusals),
			stored.map(|message| message.stored_id.as_str()),
			stored.map(|message| message.order),
			storage_code(entry.binding.storage),
			i64::from(entry.binding.generation),
		],
	)?;
	Ok(())
}

/// What the outbox of `account` says of the messages the host stores in the
/// room at `chat_key` and the product does not have yet, by stored id and
/// order.
pub fn stored_statuses(
	conn: &Connection,
	account: &[u8; 32],
	chat_key: &str,
) -> Result<BTreeMap<(String, i64), ChatOutboxStatus>, ChatStoreError> {
	let rows = room_rows(conn, account, chat_key)?;
	Ok(rows
		.into_iter()
		.filter_map(|row| {
			let status = row.entry.status()?;
			let stored = row.stored?;
			Some(((stored.stored_id, stored.order), status))
		})
		.collect())
}

/// The entries of `account` in the outbox of the room at `chat_key`, oldest
/// first.
fn room_rows(
	conn: &Connection,
	account: &[u8; 32],
	chat_key: &str,
) -> Result<Vec<OutboxRow>, ChatStoreError> {
	select_rows(
		conn,
		const_format::concatcp!(
			SELECT_ROWS,
			r#"WHERE account = ?1 AND chat_key = ?2"#,
			BY_SEQUENCE
		),
		params![account.as_slice(), chat_key],
	)
}

/// The entry of `message_id` of `account` in the outbox of the room at
/// `chat_key`.
fn load_entry(
	conn: &Connection,
	account: &[u8; 32],
	chat_key: &str,
	message_id: &str,
) -> Result<Option<OutboxRow>, ChatStoreError> {
	let rows = select_rows(
		conn,
		const_format::concatcp!(
			SELECT_ROWS,
			r#"WHERE account = ?1 AND chat_key = ?2 AND message_id = ?3"#,
			BY_SEQUENCE
		),
		params![account.as_slice(), chat_key, message_id],
	)?;
	Ok(rows.into_iter().next())
}

/// The entry `seq`.
fn load_entry_at(conn: &Connection, seq: i64) -> Result<Option<OutboxRow>, ChatStoreError> {
	let rows = select_rows(
		conn,
		const_format::concatcp!(SELECT_ROWS, r#"WHERE seq = ?1"#, BY_SEQUENCE),
		params![seq],
	)?;
	Ok(rows.into_iter().next())
}

/// Decode the entries selected in sequence order.
fn select_rows<P: Params>(
	conn: &Connection,
	sql: &str,
	params: P,
) -> Result<Vec<OutboxRow>, ChatStoreError> {
	let mut statement = conn.prepare(sql)?;
	let rows = statement
		.query_map(params, raw_outbox_row)?
		.collect::<Result<Vec<RawOutboxRow>, _>>()?;
	rows.into_iter().map(RawOutboxRow::decode).collect()
}

/// Write back what changed of an entry.
fn write_entry(conn: &Connection, row: &OutboxRow) -> Result<(), ChatStoreError> {
	let entry = &row.entry;
	let (state, product_reason) = state_columns(&entry.state);
	let (edit_body, edited_at) = edit_columns(entry.edit.as_ref());
	conn.execute(
		r#"
			UPDATE chat_outbox
			SET body = ?2, edit_body = ?3, edited_at = ?4, reactions = ?5, taken_reactions = ?6,
				state = ?7, product_reason = ?8, refusals = ?9, stored_id = ?10, stored_order = ?11,
				previous_revision = ?12, in_flight = ?13
			WHERE seq = ?1
		"#,
		params![
			row.seq,
			entry.body.encode(),
			edit_body,
			edited_at,
			entry.reactions.encode(),
			entry.taken_reactions.encode(),
			state,
			product_reason,
			i64::from(entry.refusals),
			row.stored.as_ref().map(|message| message.stored_id.as_str()),
			row.stored.as_ref().map(|message| message.order),
			row.previous.as_ref().map(Encode::encode),
			row.in_flight.as_ref().map(Encode::encode),
		],
	)?;
	Ok(())
}

/// Remove the entry `seq`.
fn remove_entry(conn: &Connection, seq: i64) -> Result<(), ChatStoreError> {
	conn.execute(
		r#"
			DELETE FROM chat_outbox
			WHERE seq = ?1
		"#,
		params![seq],
	)?;
	Ok(())
}

/// Apply `step` on `sent` to the stored message of an entry in a room the
/// host stores: the status of a new message, and the undo of a refused
/// change.
fn settle_stored(
	conn: &Connection,
	stored: &ActedMessage,
	sent: &ChatUserAction,
	step: &ChatOutboxStep,
	undo: Option<&ChatOutboxUndo>,
) -> Result<(), ChatStoreError> {
	if let ChatUserAction::NewMessage { .. } = sent {
		let status = match step {
			ChatOutboxStep::Taken { .. } => Some(ChatMessageStatus::Sent),
			ChatOutboxStep::Refused { .. } | ChatOutboxStep::GaveUp { .. } => {
				Some(ChatMessageStatus::Failed)
			},
			ChatOutboxStep::Retry { .. } | ChatOutboxStep::Dropped => None,
		};
		if let Some(status) = status {
			user_actions::advance_acted_status(conn, stored, status)?;
		}
	}
	match undo {
		None | Some(ChatOutboxUndo::Edit { .. }) => {},
		Some(ChatOutboxUndo::RemoveReaction { emoji }) => {
			let undo =
				ChatActionUndo::RemoveReaction { message: stored.clone(), emoji: emoji.clone() };
			user_actions::undo_user_action(conn, undo)?;
		},
		Some(ChatOutboxUndo::RestoreReaction { emoji }) => {
			let undo =
				ChatActionUndo::RestoreReaction { message: stored.clone(), emoji: emoji.clone() };
			user_actions::undo_user_action(conn, undo)?;
		},
	}
	Ok(())
}

/// The message an action of the outbox is about.
fn outbox_message_id(action: &ChatUserAction) -> Option<&str> {
	match action {
		ChatUserAction::NewMessage { message_id, .. } => message_id.as_deref(),
		ChatUserAction::EditMessage { message_id, .. } |
		ChatUserAction::ReactionPlaced { message_id, .. } |
		ChatUserAction::ReactionRemoved { message_id, .. } => Some(message_id),
		_ => None,
	}
}

fn raw_outbox_row(row: &Row<'_>) -> rusqlite::Result<RawOutboxRow> {
	Ok(RawOutboxRow {
		seq: row.get(0)?,
		chat_key: row.get(1)?,
		message_id: row.get(2)?,
		sent_at: row.get(3)?,
		body: row.get(4)?,
		reply_to: row.get(5)?,
		edit_body: row.get(6)?,
		edited_at: row.get(7)?,
		reactions: row.get(8)?,
		taken_reactions: row.get(9)?,
		state: row.get(10)?,
		product_reason: row.get(11)?,
		refusals: row.get(12)?,
		stored_id: row.get(13)?,
		stored_order: row.get(14)?,
		storage: row.get(15)?,
		config_generation: row.get(16)?,
		previous_revision: row.get(17)?,
		in_flight: row.get(18)?,
		account: row.get(19)?,
	})
}

impl RawOutboxRow {
	fn decode(self) -> Result<OutboxRow, ChatStoreError> {
		let edit = match (self.edit_body, self.edited_at) {
			(Some(body), Some(edited_at)) => Some(ChatOutboxEdit {
				body: dao::decode_body(&body)?,
				edited_at: dao::to_u64(edited_at),
			}),
			_ => None,
		};
		let stored = match (self.stored_id, self.stored_order) {
			(Some(stored_id), Some(order)) => Some(ActedMessage { stored_id, order }),
			_ => None,
		};
		let binding = ChatOutboxBinding {
			storage: storage_from_code(self.storage)?,
			generation: dao::to_u32(self.config_generation),
		};
		let entry = ChatOutboxEntry {
			message_id: self.message_id,
			binding,
			sent_at: dao::to_u64(self.sent_at),
			body: dao::decode_body(&self.body)?,
			reply_to: self.reply_to,
			edit,
			reactions: decode_reactions(&self.reactions)?,
			taken_reactions: decode_reactions(&self.taken_reactions)?,
			state: state_from_columns(self.state, self.product_reason)?,
			refusals: dao::to_u32(self.refusals),
		};
		let previous = self
			.previous_revision
			.map(|bytes| StoredRevision::decode_all(&mut &bytes[..]))
			.transpose()
			.map_err(|_| ChatStoreError::InvalidData {
				reason: "invalid previous chat revision".into(),
			})?;
		let in_flight = self
			.in_flight
			.map(|bytes| DispatchedChange::decode_all(&mut &bytes[..]))
			.transpose()
			.map_err(|_| ChatStoreError::InvalidData {
				reason: "invalid dispatched chat change".into(),
			})?;
		Ok(OutboxRow {
			seq: self.seq,
			chat_key: self.chat_key,
			entry,
			stored,
			previous,
			in_flight,
			account: self.account,
		})
	}
}

fn state_columns(state: &ChatOutboxState) -> (i64, Option<String>) {
	match state {
		ChatOutboxState::Sending => (SENDING, None),
		ChatOutboxState::Taken => (TAKEN, None),
		ChatOutboxState::Failed(ChatOutboxFailure::Refused { product_reason }) => {
			(REFUSED, product_reason.clone().map(ProductReason::into_text))
		},
		ChatOutboxState::Failed(ChatOutboxFailure::GaveUp) => (GAVE_UP, None),
		ChatOutboxState::Failed(ChatOutboxFailure::Stale) => (STALE, None),
	}
}

fn state_from_columns(
	state: i64,
	product_reason: Option<String>,
) -> Result<ChatOutboxState, ChatStoreError> {
	Ok(match state {
		SENDING => ChatOutboxState::Sending,
		TAKEN => ChatOutboxState::Taken,
		REFUSED => ChatOutboxState::Failed(ChatOutboxFailure::Refused {
			product_reason: product_reason.as_deref().and_then(ProductReason::new),
		}),
		GAVE_UP => ChatOutboxState::Failed(ChatOutboxFailure::GaveUp),
		STALE => ChatOutboxState::Failed(ChatOutboxFailure::Stale),
		other => {
			return Err(ChatStoreError::InvalidData {
				reason: format!("stored outbox state {other}"),
			});
		},
	})
}

fn storage_code(storage: ChatRoomStorage) -> i64 {
	match storage {
		ChatRoomStorage::Host => HOST_STORAGE,
		ChatRoomStorage::Product => PRODUCT_STORAGE,
	}
}

fn storage_from_code(code: i64) -> Result<ChatRoomStorage, ChatStoreError> {
	match code {
		HOST_STORAGE => Ok(ChatRoomStorage::Host),
		PRODUCT_STORAGE => Ok(ChatRoomStorage::Product),
		other => {
			Err(ChatStoreError::InvalidData { reason: format!("stored outbox storage {other}") })
		},
	}
}

fn edit_columns(edit: Option<&ChatOutboxEdit>) -> (Option<Vec<u8>>, Option<i64>) {
	match edit {
		Some(edit) => (Some(edit.body.encode()), Some(dao::to_i64(edit.edited_at))),
		None => (None, None),
	}
}

fn decode_reactions(bytes: &[u8]) -> Result<Vec<String>, ChatStoreError> {
	let reactions: Result<Vec<String>, _> = DecodeAll::decode_all(&mut &bytes[..]);
	reactions.map_err(|error| ChatStoreError::InvalidData {
		reason: format!("stored outbox reactions: {error}"),
	})
}
