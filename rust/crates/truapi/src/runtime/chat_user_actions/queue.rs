//! Per-product queues and dispatch of host-stored actions.

use core::pin::pin;
use std::{
	collections::{HashMap, VecDeque, hash_map::Entry},
	sync::Arc,
};

use futures::{future, future::Either};
use tracing::warn;
use truapi::ProductId;

use super::{ANSWER_LIMIT, ChatUserActions, WORKER_READY_LIMIT};
use crate::{
	chat_store::PendingChatUserAction,
	host_internal::chat_store::UserActionStore,
	host_logic::{chat_rooms, chat_rooms::ChatUserActionVerdict},
	runtime::WorkerHold,
};

impl ChatUserActions {
	fn lock_queues(
		&self,
	) -> std::sync::MutexGuard<'_, HashMap<ProductId, VecDeque<PendingChatUserAction>>> {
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
	}

	/// Send once under the original runtime and session. A session change can
	/// stop a wait for the Worker, never the answer to a dispatched action.
	async fn send(&self, action: &PendingChatUserAction) -> ChatUserActionVerdict {
		let session_ended = ChatUserActionVerdict::Refused {
			reason: "the signing session for the action is no longer active",
			product_reason: None,
		};
		let Some(session) = action.session().filter(|session| !session.is_cancelled()) else {
			return session_ended;
		};
		let services = self.services.upgrade();
		// Held from the wait for the Worker to the answer, so the Worker stays
		// up for it.
		let _hold = services.and_then(|services| {
			WorkerHold::acquire(&services, &action.product_id)
				.inspect_err(|error| warn!(%error, "chat user action for an unserved product"))
				.ok()
		});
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
			return session_ended;
		};
		let Some(Some(answer)) = answer else {
			return ChatUserActionVerdict::Refused {
				reason: "no Worker could take the action for this room declaration",
				product_reason: None,
			};
		};
		match self.within(ANSWER_LIMIT, answer).await {
			Some(answer) => chat_rooms::chat_user_action_verdict(answer),
			None => ChatUserActionVerdict::Unknown { reason: "the product did not answer in time" },
		}
	}
}

/// Queue one action behind the earlier actions of its product, and start
/// sending them if nothing does.
pub fn enqueue(actions: Arc<ChatUserActions>, action: PendingChatUserAction) {
	let product_id = action.product_id.clone();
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
