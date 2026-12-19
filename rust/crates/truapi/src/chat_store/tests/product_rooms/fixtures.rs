//! Scripted product, Worker and screen for product room tests.

use super::{
	AnsweringWorker, Arc, BoxFuture, CallError, CancellationToken, ChatMessage, ChatMessageStatus,
	ChatOutboxStatus, ChatReactionDetail, ChatRoomRegistrationStatus, ChatUserActionLink, HostInfo,
	HostPlatform, NativeProductRoom, NativeProductRoomObserver, NativeProductRoomReadiness,
	NativeProductRoomWindow, Ordering, PRODUCT_SOURCE, ProductChatMessagesQueryRequest,
	ProductChatMessagesQueryResponse, ProductChatQueryError, ProductChatReactionsQueryRequest,
	ProductChatReactionsQueryResponse, ProductChatUserActionRequest, ProductChatUserActionResponse,
	ProductContext, ProductId, ProductRoomActionAnswer, ProductRoomKey, ProductRoomLink,
	ProductRoomPageAnswer, ProductRoomReactionsAnswer, ROOM, RuntimeServices, Screen,
	ScriptedProduct, Spawner, SqliteChatStore, WorkerHold, block_on, create_room, future,
	open_product_room, open_store, product_ctx, room, test_support,
};

/// Declare a product-stored room and return its initial configuration generation.
pub fn kept_room() -> (tempfile::TempDir, SqliteChatStore, ProductContext, u32) {
	let (dir, _path, store) = open_store();
	let ctx = product_ctx("example.dot");
	assert_eq!(
		create_room(&store, &ctx, ROOM, PRODUCT_SOURCE),
		Ok(ChatRoomRegistrationStatus::New)
	);
	let generation = room(&store, &ctx, ROOM).unwrap().config_generation;
	(dir, store, ctx, generation)
}

/// Address the shared room of this product.
pub fn key(ctx: &ProductContext) -> ProductRoomKey {
	ProductRoomKey { product_id: ctx.product_id.clone(), room_id: ROOM.into() }
}

/// Make a delivered message from another participant.
pub fn contact(id: &str) -> ChatMessage {
	ChatMessage { status: ChatMessageStatus::Delivered, ..super::message(id, "contact", "hi") }
}

/// Answer a page request without a continuation.
pub fn page(messages: Vec<ChatMessage>) -> ProductRoomPageAnswer {
	Ok(ProductChatMessagesQueryResponse { messages, next: None })
}

/// Wait for the answer within the test suite's deadline.
pub fn finish<T>(request: impl Future<Output = T>) -> T {
	test_support::finish(test_support::ANSWER_WAIT, request)
}

impl ProductRoomLink for ScriptedProduct {
	fn messages_page(
		&self,
		_product_id: &ProductId,
		request: ProductChatMessagesQueryRequest,
	) -> BoxFuture<'static, ProductRoomPageAnswer> {
		self.asked.lock().unwrap().push(request);
		if let Some(page) = self.pending_page.lock().unwrap().take() {
			return Box::pin(async move { page.await.unwrap_or(Err(CallError::Cancelled)) });
		}
		let mut pages = self.pages.lock().unwrap();
		let answer = if pages.is_empty() { Err(CallError::Unsupported) } else { pages.remove(0) };
		Box::pin(future::ready(answer))
	}

	fn user_action(
		&self,
		_product_id: &ProductId,
		generation: u32,
		request: ProductChatUserActionRequest,
	) -> BoxFuture<'static, ProductRoomActionAnswer> {
		self.acted.lock().unwrap().push((generation, request.action));
		if let Some(answer) = self.pending_action.lock().unwrap().take() {
			return Box::pin(async move { answer.await.unwrap_or(Err(CallError::Cancelled)) });
		}
		let mut answers = self.answers.lock().unwrap();
		let answer = if answers.is_empty() {
			Ok(ProductChatUserActionResponse::Acknowledged)
		} else {
			answers.remove(0)
		};
		Box::pin(future::ready(answer))
	}

	fn reactions(
		&self,
		_product_id: &ProductId,
		_request: ProductChatReactionsQueryRequest,
	) -> BoxFuture<'static, ProductRoomReactionsAnswer> {
		Box::pin(future::ready(Err(CallError::Domain(ProductChatQueryError::NotAvailable))))
	}

	fn hold_worker(&self, _product_id: &ProductId) -> Option<WorkerHold> {
		None
	}
}

impl NativeProductRoomObserver for Screen {
	fn on_window(&self, window: NativeProductRoomWindow) {
		self.windows.lock().unwrap().push(window);
	}

	fn on_closed(&self) {
		self.closed.store(true, Ordering::SeqCst);
	}
}

impl Screen {
	/// Return the most recent window, if the screen has received one.
	pub fn last(&self) -> Option<NativeProductRoomWindow> {
		self.windows.lock().unwrap().last().cloned()
	}

	/// List visible message ids in screen order.
	pub fn ids(&self) -> Vec<String> {
		self.last()
			.map(|window| {
				window.messages.into_iter().map(|shown| shown.message.message_id).collect()
			})
			.unwrap_or_default()
	}

	/// Whether the latest window has finished loading.
	pub fn ready(&self) -> bool {
		self.last()
			.is_some_and(|window| window.readiness == NativeProductRoomReadiness::Ready)
	}
}

/// Attach the scripted product and observe the room on a fresh screen.
pub fn open(
	store: &SqliteChatStore,
	ctx: &ProductContext,
	product: &Arc<ScriptedProduct>,
) -> (Arc<NativeProductRoom>, Arc<Screen>) {
	assert!(store.product_rooms().install_link(product.clone()), "a fresh store takes a link");
	let screen = Arc::new(Screen::default());
	let room =
		block_on(open_product_room(store, key(ctx), screen.clone())).expect("the room opens");
	(room, screen)
}

/// The id, status and outbox status of each message the screen shows last.
pub fn shown_outbox(screen: &Screen) -> Vec<(String, ChatMessageStatus, Option<ChatOutboxStatus>)> {
	let messages = screen.last().map(|window| window.messages).unwrap_or_default();
	messages
		.into_iter()
		.map(|shown| (shown.message.message_id, shown.message.status, shown.outbox))
		.collect()
}

impl ChatUserActionLink for AnsweringWorker {
	fn user_action(
		&self,
		request: ProductChatUserActionRequest,
		_session: CancellationToken,
	) -> BoxFuture<'static, ProductRoomActionAnswer> {
		self.sent.lock().unwrap().push(request);
		if let Some(answer) = self.pending_action.lock().unwrap().take() {
			return Box::pin(async move { answer.await.unwrap_or(Err(CallError::Cancelled)) });
		}
		Box::pin(future::ready(Ok(ProductChatUserActionResponse::Acknowledged)))
	}

	fn messages_query(
		&self,
		request: ProductChatMessagesQueryRequest,
		_session: CancellationToken,
	) -> BoxFuture<'static, ProductRoomPageAnswer> {
		self.pages.lock().unwrap().push(request);
		if let Some(answer) = self.pending_page.lock().unwrap().take() {
			return Box::pin(async move { answer.await.unwrap_or(Err(CallError::Cancelled)) });
		}
		Box::pin(future::ready(page(Vec::new())))
	}

	fn reactions_query(
		&self,
		request: ProductChatReactionsQueryRequest,
		_session: CancellationToken,
	) -> BoxFuture<'static, ProductRoomReactionsAnswer> {
		let detail = |participant_id: &str| ChatReactionDetail {
			participant_id: participant_id.to_owned(),
			emoji: "👍".to_owned(),
			timestamp: 1,
		};
		let reactions = match request.message_id.as_str() {
			"forged" => vec![detail(" contact")],
			_ => vec![detail("contact")],
		};
		Box::pin(future::ready(Ok(ProductChatReactionsQueryResponse { reactions })))
	}
}

/// Wait until both pending operations hold the open screen's Worker.
pub fn wait_for_page_and_action(services: &RuntimeServices, ctx: &ProductContext) {
	test_support::wait_until(
		|| services.workers().count(&ctx.product_id) == 3,
		"the open screen, page and action each hold the product's Worker",
	);
}

/// Run the product's Worker against the test stack and stub platform.
pub fn room_services() -> Arc<RuntimeServices> {
	RuntimeServices::new(
		test_support::stub_platform(),
		HostInfo {
			name: "Host".into(),
			icon: None,
			version: None,
			platform: HostPlatform::Unknown,
		},
		test_support::dot_test_stack(),
		Spawner::for_test(),
	)
}
