//! Per-product queues and dispatch of host-stored actions.

use core::{pin::pin, time::Duration};
use std::{
	collections::{HashMap, VecDeque, hash_map::Entry},
	sync::{Arc, Weak},
};

use futures::{future, future::Either};
use tracing::warn;
use truapi::{ProductId, latest::ChatUserAction};

use super::{
	ACTION_LIMIT, ChatUserActions, QueuedAction, SEND_LIMIT, WORKER_READY_LIMIT, product_rooms,
};
use crate::{
	chat_store::{ChatOutboxRoom, PendingChatUserAction},
	host_internal::chat_store::UserActionStore,
	host_logic::chat_rooms::{self, ChatUserActionVerdict},
};

/// How long the Worker has to answer after dispatch.
///
/// Sending a new message or a payment gets the longer send deadline.
pub fn action_limit(action: &ChatUserAction) -> Duration {
	match action {
		ChatUserAction::NewMessage { .. } | ChatUserAction::SendPayment => SEND_LIMIT,
		_ => ACTION_LIMIT,
	}
}

/// Serialize ordinary actions and durable sends in the same room.
///
/// Both senders hold the same gate while waiting for the Worker's answer.
pub fn room_gate(actions: &ChatUserActions, room: ChatOutboxRoom) -> Arc<async_lock::Mutex<()>> {
	let mut gates = actions.room_gates.lock().expect("chat room gates mutex poisoned");
	if let Some(gate) = gates.get(&room).and_then(Weak::upgrade) {
		return gate;
	}
	gates.retain(|_, gate| gate.strong_count() != 0);
	let gate = Arc::new(async_lock::Mutex::new(()));
	gates.insert(room, Arc::downgrade(&gate));
	gate
}

impl ChatUserActions {
	fn lock_queues(&self) -> std::sync::MutexGuard<'_, HashMap<ProductId, VecDeque<QueuedAction>>> {
		self.queues.lock().expect("chat user action queues mutex poisoned")
	}

	/// Send the queued actions of `product_id` one after another until none
	/// is left.
	async fn send_queued(&self, product_id: ProductId) {
		loop {
			let action = {
				let mut queues = self.lock_queues();
				let Some(queue) = queues.get_mut(&product_id) else {
					return;
				};
				match queue.pop_front() {
					Some(action) => action,
					None => {
						queues.remove(&product_id);
						return;
					},
				}
			};
			let room_id = match &action {
				QueuedAction::Stored(action) => action.request.room_id.clone(),
				QueuedAction::ProductRoom(action) => action.request.room_id.clone(),
			};
			let gate = room_gate(self, ChatOutboxRoom { product_id: product_id.clone(), room_id });
			let installed = self.installed();
			let _turn = match &action {
				QueuedAction::Stored(action) => match action.session() {
					Some(session) => {
						let ended = installed.store.declaration_ended(action);
						let turn = installed.while_signed_in(session, gate.lock());
						match future::select(pin!(ended), pin!(turn)).await {
							Either::Left(_) => None,
							Either::Right((turn, _)) => turn,
						}
					},
					None => None,
				},
				QueuedAction::ProductRoom(action) => {
					installed.while_query(&action.origin, gate.lock()).await
				},
			};
			match action {
				QueuedAction::Stored(action) => self.send_stored(action).await,
				QueuedAction::ProductRoom(action) => {
					let answer = product_rooms::send_to_product_room(self, &action).await;
					// The screen that sent the action may have closed.
					let _ = action.answer.send(answer);
				},
			}
		}
	}

	/// Send one action of a room the host stores, and write its verdict.
	async fn send_stored(&self, action: PendingChatUserAction) {
		let verdict = self.send(&action).await;
		let room_id = action.request.room_id.clone();
		let kind = action.kind();
		match &verdict {
			ChatUserActionVerdict::Accepted => {},
			ChatUserActionVerdict::Refused { reason, .. } => {
				warn!(%room_id, kind, %reason, "the product refused a chat user action");
			},
			ChatUserActionVerdict::Unknown { reason } => {
				warn!(%room_id, kind, %reason, "a chat user action has no known outcome");
			},
		}
		if let Err(error) = self.installed().store.settle_user_action(action, verdict).await {
			warn!(%room_id, kind, %error, "the chat store did not keep a user action verdict");
		}
	}

	/// Send once under the original runtime and session. A session change can
	/// stop a wait for the Worker, never the answer to a dispatched action.
	async fn send(&self, action: &PendingChatUserAction) -> ChatUserActionVerdict {
		let installed = self.installed();
		let replaced = ChatUserActionVerdict::Refused {
			reason: "the runtime or signing session for the action is no longer active",
			product_reason: None,
		};
		let Some(session) = action.session().filter(|session| !session.is_cancelled()) else {
			return replaced;
		};
		if !installed.current() {
			return replaced;
		}
		// Held from the wait for the Worker to the answer, so the Worker stays
		// up for it.
		let _hold = self.hold(&action.product_id);
		let start = self.installed().store.start_user_action(action, |connection| {
			let link = self
				.lock_links()
				.get(&action.product_id)?
				.iter()
				.find(|worker| worker.connection == connection)?
				.link
				.clone();
			Some(link.user_action(action.request.clone(), session.clone()))
		});
		let ready = self.within(WORKER_READY_LIMIT, start);
		let Either::Right((answer, _)) = future::select(session.cancelled(), pin!(ready)).await
		else {
			return replaced;
		};
		let Some(Some(answer)) = answer else {
			return ChatUserActionVerdict::Refused {
				reason: "no Worker could take the action for this room declaration",
				product_reason: None,
			};
		};
		match self.within(action_limit(&action.request.action), answer).await {
			Some(answer) => chat_rooms::chat_user_action_verdict(answer),
			None => ChatUserActionVerdict::Unknown { reason: "the product did not answer in time" },
		}
	}
}

/// Queue one action behind the earlier actions of its product, and start
/// sending them if nothing does.
pub fn enqueue(actions: Arc<ChatUserActions>, product_id: ProductId, action: QueuedAction) {
	match actions.lock_queues().entry(product_id.clone()) {
		Entry::Occupied(mut queue) => {
			queue.get_mut().push_back(action);
			return;
		},
		Entry::Vacant(queue) => {
			queue.insert(VecDeque::from([action]));
		},
	}
	let spawner = actions.spawner.clone();
	spawner.spawn(async move { actions.send_queued(product_id).await });
}
