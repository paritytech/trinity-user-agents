//! One sender per active room of the signed-in account. Store revisions wake
//! the sender after enqueue, retry and restart. Links wake a waiting room.

use core::{pin::pin, time::Duration};
use std::{collections::HashSet, sync::Arc};

use futures::{
	StreamExt,
	future::{self, Either},
	stream::FuturesUnordered,
};
use tracing::warn;
use truapi::{
	CallError, CancellationToken,
	latest::{ChatUserAction, ProductChatUserActionResponse},
};

use super::{ChatUserActions, WORKER_READY_LIMIT, WorkerLink, malformed, queue};
use crate::{
	chat_store::{
		ChatOutboxNext, ChatOutboxRoom, ChatOutboxSession, ChatStoreError, OutboxDispatch,
		SqliteChatStore,
	},
	host_internal::chat_store::UserActionStore,
	host_logic::chat_rooms::{
		self, ChatOutboxAttempt, ChatOutboxRoute, ChatOutboxStep, ChatOutboxWait, ChatRoomStorage,
	},
	platform::validate_chat_created_message,
};

enum Next {
	Check,
	Idle,
	Worker,
	Delay(Duration),
}

impl ChatUserActions {
	/// Bind the sender to the runtime that installed `store` and its account.
	///
	/// Retain the binding until shutdown. A newer owner retires the sender.
	///
	/// # Panics
	/// Panics if called before installing the store.
	#[must_use = "dropping the binding stops delivery"]
	pub fn bind_outbox(self: &Arc<Self>, store: &SqliteChatStore) -> Arc<ChatOutboxSession> {
		let installed = self.installed();
		let session = installed.session.clone();
		let store = store.for_worker(installed.owner);
		let binding = store.bind_outbox(session.clone(), &self.spawner);
		let actions = self.clone();
		let delivery = async move {
			let mut changes = session.subscribe();
			let follow = async {
				while changes.next().await.is_some() {
					let Some(lifetime) = session.lifetime() else { continue };
					let Some(account) = store.signed_in_account() else { continue };
					actions.send_account(&store, account, &lifetime).await;
				}
			};
			actions.installed().while_current(follow).await;
		};
		binding.retain_delivery(|| self.spawner.spawn_observation(delivery));
		binding
	}

	async fn send_account(
		&self,
		store: &SqliteChatStore,
		account: [u8; 32],
		session: &CancellationToken,
	) {
		let mut changes = pin!(store.outbox_changes().take_until(session.cancelled()));
		let mut active = HashSet::new();
		let mut running = FuturesUnordered::new();
		loop {
			if running.is_empty() {
				if changes.next().await.is_none() {
					break;
				}
			} else {
				match future::select(running.next(), changes.next()).await {
					Either::Left((Some(room), _)) => {
						active.remove(&room);
					},
					Either::Right((None, _)) => break,
					_ => {},
				}
			}
			if session.is_cancelled() {
				break;
			}
			// Re-read on completion too: an enqueue can race the last empty
			// read of a room whose sender was still active at notification.
			let rooms = match store.outbox_rooms(&account).await {
				Ok(rooms) => rooms,
				Err(error) => {
					warn!(?error, "could not read pending chat rooms");
					continue;
				},
			};
			for room in rooms {
				if active.insert(room.clone()) {
					running.push(async move {
						self.send_room(store, account, &room, session).await;
						room
					});
				}
			}
		}
		// An action that reached the Worker still needs its bounded verdict.
		while running.next().await.is_some() {}
	}

	async fn send_room(
		&self,
		store: &SqliteChatStore,
		account: [u8; 32],
		room: &ChatOutboxRoom,
		session: &CancellationToken,
	) {
		let _hold = self.hold(&room.product_id);
		let gate = queue::room_gate(self, room.clone());
		let installed = self.installed();
		while !session.is_cancelled() &&
			store.signed_in_account() == Some(account) &&
			installed.current()
		{
			let mut linked = pin!(self.link_changes.notified());
			linked.as_mut().enable();
			let next = {
				let Some(_turn) = installed.while_signed_in(session, gate.lock()).await else {
					return;
				};
				self.send_next(store, account, room, session).await
			};
			match next {
				Ok(Next::Worker) => {
					let wait = self.within(WORKER_READY_LIMIT, linked);
					installed.while_signed_in(session, wait).await;
				},
				Ok(Next::Delay(delay)) => {
					installed.while_signed_in(session, self.timer.sleep(delay)).await;
				},
				Ok(Next::Check) => {},
				Ok(Next::Idle) => return,
				Err(error) => {
					warn!(?error, "could not advance a chat outbox");
					let delay = self.timer.sleep(chat_rooms::chat_outbox_retry_delay(0));
					installed.while_signed_in(session, delay).await;
				},
			}
		}
	}

	async fn send_next(
		&self,
		store: &SqliteChatStore,
		account: [u8; 32],
		room: &ChatOutboxRoom,
		session: &CancellationToken,
	) -> Result<Next, ChatStoreError> {
		let Some(mut next) = store.outbox_next(&account, &room.product_id, &room.room_id).await?
		else {
			return Ok(Next::Idle);
		};
		if next.route == ChatOutboxRoute::AwaitRegistration {
			let registered = async {
				loop {
					let mut changed = pin!(self.link_changes.notified());
					changed.as_mut().enable();
					match store.outbox_next(&account, &room.product_id, &room.room_id).await {
						Ok(Some(current))
							if current.route == ChatOutboxRoute::AwaitRegistration =>
						{
							changed.await
						},
						other => return other,
					}
				}
			};
			let wait = self.within(WORKER_READY_LIMIT, registered);
			let Some(ready) = self.installed().while_signed_in(session, wait).await else {
				return Ok(Next::Idle);
			};
			if let Some(current) = ready {
				let Some(current) = current? else { return Ok(Next::Idle) };
				next = current;
			} else {
				// The timer can win while the registration's wake is waiting for SQLite.
				let current = store.outbox_next(&account, &room.product_id, &room.room_id).await?;
				if current.as_ref() != Some(&next) {
					return Ok(Next::Check);
				}
			}
		}
		let attempt = if next.route == ChatOutboxRoute::AwaitRegistration {
			self.missing_worker(room)
		} else {
			let Some(attempt) = self.dispatch_outbox(store, room, &next, session).await? else {
				return Ok(Next::Check);
			};
			attempt
		};
		let step = chat_rooms::chat_outbox_step(
			&next.action,
			next.binding.storage,
			next.refusals,
			attempt,
		);
		let wait = match &step {
			ChatOutboxStep::Retry { after: ChatOutboxWait::Worker, .. } => Next::Worker,
			ChatOutboxStep::Retry { after: ChatOutboxWait::Delay, refusals, .. } => {
				Next::Delay(chat_rooms::chat_outbox_retry_delay(*refusals))
			},
			_ => Next::Check,
		};
		store
			.settle_outbox_action(&room.product_id, &room.room_id, next, step, session)
			.await?;
		Ok(wait)
	}

	fn missing_worker(&self, room: &ChatOutboxRoom) -> ChatOutboxAttempt {
		if self
			.lock_links()
			.get(&room.product_id)
			.is_some_and(|workers| !workers.is_empty())
		{
			ChatOutboxAttempt::NotRegistered
		} else {
			ChatOutboxAttempt::NoWorker
		}
	}

	async fn dispatch_outbox(
		&self,
		store: &SqliteChatStore,
		room: &ChatOutboxRoom,
		next: &ChatOutboxNext,
		session: &CancellationToken,
	) -> Result<Option<ChatOutboxAttempt>, ChatStoreError> {
		let ready = async {
			loop {
				let mut changed = pin!(self.link_changes.notified());
				changed.as_mut().enable();
				let available = match next.binding.storage {
					ChatRoomStorage::Host => store
						.registered_connection(&room.product_id, &room.room_id)
						.is_some_and(|connection| self.is_linked(&room.product_id, connection)),
					ChatRoomStorage::Product => self
						.lock_links()
						.get(&room.product_id)
						.is_some_and(|workers| WorkerLink::product_room(workers, None).is_some()),
				};
				if available {
					return;
				}
				changed.await;
			}
		};
		let wait = self.within(WORKER_READY_LIMIT, ready);
		let Some(ready) = self.installed().while_signed_in(session, wait).await else {
			return Ok(None);
		};
		if ready.is_none() {
			return Ok(Some(match next.binding.storage {
				ChatRoomStorage::Host => self.missing_worker(room),
				ChatRoomStorage::Product => ChatOutboxAttempt::NoWorker,
			}));
		};
		let dispatch = store
			.start_outbox_action(room, next, session, |connection, request, session| {
				let link = {
					let links = self.lock_links();
					let workers = links.get(&room.product_id)?;
					let selected = match next.binding.storage {
						ChatRoomStorage::Host => {
							workers.iter().find(|worker| Some(worker.connection) == connection)
						},
						ChatRoomStorage::Product => WorkerLink::product_room(workers, connection),
					};
					selected?.link.clone()
				};
				Some(link.user_action(request, session))
			})
			.await?;
		let sent = match dispatch {
			OutboxDispatch::Changed => return Ok(None),
			OutboxDispatch::NoWorker => return Ok(Some(ChatOutboxAttempt::NoWorker)),
			OutboxDispatch::Started(sent) => sent,
		};
		let answer = self.within(queue::action_limit(&next.action), sent);
		let answer = if matches!(next.action, ChatUserAction::NewMessage { .. }) {
			let settled = store.wait_for_send_end(next.seq);
			match future::select(pin!(answer), pin!(settled)).await {
				Either::Left((answer, _)) => answer,
				Either::Right((result, _)) => return result.map(|()| None),
			}
		} else {
			answer.await
		};
		let Some(answer) = answer else { return Ok(Some(ChatOutboxAttempt::NoAnswer)) };
		let answer = match answer {
			Ok(ProductChatUserActionResponse::MessageCreated(message)) => {
				if message.origin.participant_id != "user" ||
					!matches!(&next.action, ChatUserAction::NewMessage { message_id: Some(id), .. } if id == &message.message_id)
				{
					Err(CallError::MalformedFrame {
						reason: "created message does not match the send".into(),
					})
				} else {
					validate_chat_created_message(message, &self.hop_nodes())
						.map(ProductChatUserActionResponse::MessageCreated)
						.map_err(malformed)
				}
			},
			other => other,
		};
		Ok(Some(ChatOutboxAttempt::Answered(Box::new(answer))))
	}
}
