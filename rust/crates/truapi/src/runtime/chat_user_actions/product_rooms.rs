//! Requests to the Worker of a room whose product stores its messages.

use core::{pin::pin, time::Duration};
use std::sync::Arc;

use futures::{
	channel::oneshot,
	future,
	future::{BoxFuture, Either},
};
use truapi::{CallError, ProductId, latest};

use super::{
	ChatUserActionLink, ChatUserActions, ProductRoomAction, ProductRoomRoute, QueuedAction,
	WORKER_READY_LIMIT, WorkerLink, queue,
};
use crate::{
	chat_store::{
		ChatStoreError, ProductRoomActionAnswer, ProductRoomLink, ProductRoomPageAnswer,
		ProductRoomReactionsAnswer,
	},
	host_internal::chat_store::{ProductRequestOrigin, UserActionStore},
	platform,
	runtime::WorkerHold,
};

const PAGE_LIMIT: Duration = Duration::from_secs(10);

const REACTION_LOOKUP_LIMIT: Duration = Duration::from_secs(5);

impl ChatUserActions {
	async fn check_action_room(
		&self,
		action: &ProductRoomAction,
	) -> Result<(), CallError<latest::ProductChatUserActionError>> {
		match self
			.product_room_generation(&action.origin.product_id, &action.request.room_id)
			.await
		{
			Ok(Some(generation)) if generation == action.generation => Ok(()),
			Ok(_) => Err(CallError::Domain(latest::ProductChatUserActionError::NotAvailable)),
			Err(error) => Err(CallError::HostFailure { reason: error.to_string() }),
		}
	}

	/// Ask the product of a room it stores for one page, and screen the
	/// answer. A room that does not keep its messages in the product is
	/// `NotAvailable` without asking.
	async fn product_room_page(
		&self,
		origin: &ProductRequestOrigin,
		request: latest::ProductChatMessagesQueryRequest,
	) -> ProductRoomPageAnswer {
		let request = platform::validate_chat_messages_query(request).map_err(super::malformed)?;
		let page_size = request.page_size;
		let generation = self.page_generation(&origin.product_id, &request.room_id).await?;
		let _hold = self.hold(&origin.product_id);
		let dispatched = self
			.start_product(origin, generation, |link| {
				Some(link.messages_query(request, origin.session.clone()))
			})
			.await
			.ok_or(CallError::Unsupported)?;
		let page = self
			.within(PAGE_LIMIT, dispatched)
			.await
			.unwrap_or_else(|| Err(super::answer_timed_out()))?;
		platform::validate_chat_messages_page(page, page_size, &self.hop_nodes())
			.map_err(super::malformed)
	}

	async fn page_generation(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<u32, CallError<latest::ProductChatQueryError>> {
		self.product_room_generation(product_id, room_id)
			.await
			.map_err(|error| CallError::HostFailure { reason: error.to_string() })?
			.ok_or(CallError::Domain(latest::ProductChatQueryError::NotAvailable))
	}

	/// Ask the product of a room that declares `reaction_details` who reacted
	/// to one of its messages, and screen the answer. Any other room is
	/// `NotAvailable` without asking.
	async fn product_room_reactions(
		&self,
		origin: &ProductRequestOrigin,
		request: latest::ProductChatReactionsQueryRequest,
	) -> ProductRoomReactionsAnswer {
		let request = latest::ProductChatReactionsQueryRequest {
			room_id: platform::check_chat_identifier("roomId", &request.room_id)
				.map_err(super::malformed)?,
			message_id: platform::check_chat_identifier("messageId", &request.message_id)
				.map_err(super::malformed)?,
		};
		let installed = self.installed();
		let generation = match installed.store.room(&origin.product_id, &request.room_id).await {
			Ok(Some(room)) if room.config.product_source && room.config.reaction_details => {
				room.config_generation
			},
			Ok(_) => return Err(CallError::Domain(latest::ProductChatQueryError::NotAvailable)),
			Err(error) => return Err(CallError::HostFailure { reason: error.to_string() }),
		};
		let _hold = self.hold(&origin.product_id);
		let dispatched = self
			.start_product(origin, generation, |link| {
				Some(link.reactions_query(request, origin.session.clone()))
			})
			.await
			.ok_or(CallError::Unsupported)?;
		let answer = self
			.within(REACTION_LOOKUP_LIMIT, dispatched)
			.await
			.unwrap_or_else(|| Err(super::answer_timed_out()))?;
		platform::validate_chat_reactions_answer(answer).map_err(super::malformed)
	}

	/// The configuration generation of a room whose product keeps its
	/// messages; `None` for any other room, or a host without a store.
	async fn product_room_generation(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<Option<u32>, ChatStoreError> {
		let Some(installed) = self.installed.get() else {
			return Ok(None);
		};
		let room = installed.store.room(product_id, room_id).await?;
		Ok(room
			.filter(|room| room.config.product_source)
			.map(|room| room.config_generation))
	}

	/// A registration only selects among ready Workers of a product room.
	/// The latest ready connection serves a v0.2 room without registration.
	async fn start_product<T: Send + 'static>(
		&self,
		origin: &ProductRequestOrigin,
		generation: u32,
		start: impl FnOnce(Arc<dyn ChatUserActionLink>) -> Option<BoxFuture<'static, T>>,
	) -> Option<BoxFuture<'static, T>> {
		let installed = self.installed();
		let ready = async {
			let mut start = Some(start);
			loop {
				let mut changed = pin!(self.link_changes.notified());
				changed.as_mut().enable();
				let answer = installed
					.store
					.start_product_request(origin, generation, |preferred| {
						let link = {
							let links = self.lock_links();
							let workers = links.get(&origin.product_id)?;
							WorkerLink::product_room(workers, preferred)?.link.clone()
						};
						start.take()?(link)
					})
					.await;
				if start.is_none() {
					return answer;
				}
				changed.await;
			}
		};
		let ended = future::select(origin.session.cancelled(), origin.declaration.cancelled());
		let cancelled = future::select(installed.retired.cancelled(), ended);
		let wait = self.within(WORKER_READY_LIMIT, ready);
		match future::select(cancelled, pin!(wait)).await {
			Either::Left(_) => None,
			Either::Right((answer, _)) => answer.flatten(),
		}
	}
}

/// Send one action of a room the product stores once, while the room
/// still keeps its messages in the product under the configuration the
/// user acted in, and screen the answer.
pub async fn send_to_product_room(
	actions: &ChatUserActions,
	action: &ProductRoomAction,
) -> ProductRoomActionAnswer {
	let origin = &action.origin;
	let installed = actions.installed();
	if origin.session.is_cancelled() ||
		origin.declaration.is_cancelled() ||
		!installed.current() ||
		action.answer.is_canceled()
	{
		return Err(CallError::Unsupported);
	}
	actions.check_action_room(action).await?;
	// This version carries no payment, so a payment never reaches the
	// product.
	if matches!(action.request.action, latest::ChatUserAction::SendPayment) {
		return Err(CallError::Unsupported);
	}
	let _hold = actions.hold(&origin.product_id);
	let dispatched = actions
		.start_product(origin, action.generation, |link| {
			(!action.answer.is_canceled())
				.then(|| link.user_action(action.request.clone(), origin.session.clone()))
		})
		.await
		.ok_or(CallError::Unsupported)?;
	let wait = installed
		.while_current(actions.within(queue::action_limit(&action.request.action), dispatched));
	let Either::Right((Some(answer), _)) =
		future::select(origin.declaration.cancelled(), pin!(wait)).await
	else {
		return Err(CallError::Cancelled);
	};
	let answer = answer.unwrap_or_else(|| Err(super::answer_timed_out()))?;
	match answer {
		latest::ProductChatUserActionResponse::MessageCreated(message) => {
			platform::validate_chat_created_message(message, &actions.hop_nodes())
				.map(latest::ProductChatUserActionResponse::MessageCreated)
				.map_err(super::malformed)
		},
		latest::ProductChatUserActionResponse::Acknowledged => {
			Ok(latest::ProductChatUserActionResponse::Acknowledged)
		},
	}
}

impl ProductRoomRoute {
	fn origin(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Option<(Arc<ChatUserActions>, ProductRequestOrigin)> {
		let actions = self.actions.upgrade()?;
		let installed = actions.installed.get()?;
		if self.session.is_cancelled() || !installed.current() {
			return None;
		}
		let origin = ProductRequestOrigin {
			owner: installed.owner,
			product_id: product_id.clone(),
			room_id: room_id.to_owned(),
			session: self.session.clone(),
			declaration: installed.store.product_declaration(product_id, room_id),
		};
		Some((actions, origin))
	}
}

impl ProductRoomLink for ProductRoomRoute {
	fn messages_page(
		&self,
		product_id: &ProductId,
		request: latest::ProductChatMessagesQueryRequest,
	) -> BoxFuture<'static, ProductRoomPageAnswer> {
		let origin = self.origin(product_id, &request.room_id);
		Box::pin(async move {
			let (actions, origin) = origin.ok_or(CallError::Unsupported)?;
			let page = actions.product_room_page(&origin, request);
			actions
				.installed()
				.while_query(&origin, page)
				.await
				.unwrap_or(Err(CallError::Unsupported))
		})
	}

	fn user_action(
		&self,
		product_id: &ProductId,
		generation: u32,
		request: latest::ProductChatUserActionRequest,
	) -> BoxFuture<'static, ProductRoomActionAnswer> {
		let Some((actions, origin)) = self.origin(product_id, &request.room_id) else {
			return Box::pin(future::ready(Err(CallError::Unsupported)));
		};
		let (answer, answered) = oneshot::channel();
		let action = ProductRoomAction { origin, generation, request, answer };
		queue::enqueue(actions, product_id.clone(), QueuedAction::ProductRoom(action));
		// A runtime that stops before the answer drops the sender: the
		// outcome is unknown.
		Box::pin(async move { answered.await.unwrap_or(Err(CallError::Cancelled)) })
	}

	fn reactions(
		&self,
		product_id: &ProductId,
		request: latest::ProductChatReactionsQueryRequest,
	) -> BoxFuture<'static, ProductRoomReactionsAnswer> {
		let origin = self.origin(product_id, &request.room_id);
		Box::pin(async move {
			let (actions, origin) = origin.ok_or(CallError::Unsupported)?;
			let reactions = actions.product_room_reactions(&origin, request);
			actions
				.installed()
				.while_query(&origin, reactions)
				.await
				.unwrap_or(Err(CallError::Unsupported))
		})
	}

	fn hold_worker(&self, product_id: &ProductId) -> Option<WorkerHold> {
		let actions = self.actions.upgrade()?;
		if self.session.is_cancelled() || !actions.installed.get()?.current() {
			return None;
		}
		actions.hold(product_id)
	}
}
