//! Scripted Worker and runtime for action delivery tests.

use super::{
	Answer, Arc, BoxFuture, CallError, CancellationToken, ChatMessageBody, ChatMessageStatus,
	ChatPlatform, ChatRoomConfig, ChatUserAction, ChatUserActionLink, ChatUserActions, Fixture,
	ManualTimer, NativeChatSendRoute, ProductContext, ProductId, ROOM, ScriptedWorker,
	SessionState, Spawner, SqliteChatStore, UserActionRegistration, Weak, block_on, future, latest,
	oneshot,
};

impl ChatUserActionLink for ScriptedWorker {
	fn user_action(
		&self,
		request: latest::ProductChatUserActionRequest,
		session: CancellationToken,
	) -> BoxFuture<'static, Answer> {
		let worker = self.clone();
		Box::pin(async move {
			if session.is_cancelled() {
				return Err(CallError::Denied);
			}
			let (answer, answered) = oneshot::channel();
			// The answer slot exists before the test can see the request.
			worker.answers.lock().unwrap().push(answer);
			worker.sent.lock().unwrap().push(request);
			answered.await.unwrap_or_else(|_| {
				Err(CallError::HostFailure { reason: "the worker went away".into() })
			})
		})
	}

	fn messages_query(
		&self,
		_request: latest::ProductChatMessagesQueryRequest,
		_session: CancellationToken,
	) -> BoxFuture<
		'static,
		Result<latest::ProductChatMessagesQueryResponse, CallError<latest::ProductChatQueryError>>,
	> {
		Box::pin(future::ready(Err(CallError::Unsupported)))
	}

	fn reactions_query(
		&self,
		_request: latest::ProductChatReactionsQueryRequest,
		_session: CancellationToken,
	) -> BoxFuture<
		'static,
		Result<latest::ProductChatReactionsQueryResponse, CallError<latest::ProductChatQueryError>>,
	> {
		Box::pin(future::ready(Err(CallError::Unsupported)))
	}
}

impl ScriptedWorker {
	/// Snapshot the actions received by this connection in dispatch order.
	pub fn sent(&self) -> Vec<ChatUserAction> {
		self.sent.lock().unwrap().iter().map(|request| request.action.clone()).collect()
	}

	/// Answer the oldest action not answered yet.
	pub fn answer(&self, answer: Answer) {
		let waiting = self.answers.lock().unwrap().remove(0);
		waiting.send(answer).expect("the core still waits for the answer");
	}
}

/// A store with a room of the product registered for user actions, sending
/// through a fresh [`ChatUserActions`].
pub fn fixture() -> Fixture {
	let dir = tempfile::tempdir().unwrap();
	let store =
		Arc::new(block_on(SqliteChatStore::open(&dir.path().join("chat.sqlite3"))).unwrap());
	let timer = Arc::new(ManualTimer::default());
	let actions = Arc::new(ChatUserActions::new(Weak::new(), Spawner::for_test(), timer.clone()));
	let session = SessionState::new();
	session.set_session(crate::test_support::session_info());
	assert!(actions.install(store.clone(), session.clone()), "the first store installs");
	let ctx = ProductContext::new(ProductId::for_test("actions.dot"));
	let fixture = Fixture { _dir: dir, store, actions, session, timer, ctx };
	fixture.declare_room();
	let owner = fixture.actions.installed.get().expect("installed").owner;
	assert_eq!(
		block_on(fixture.store.register_user_actions(&fixture.ctx.product_id, ROOM, owner)),
		Ok(UserActionRegistration::Registered)
	);
	fixture
}

impl Fixture {
	/// Declare the room again, which ends its registration.
	pub fn declare_room(&self) {
		let request = latest::HostChatCreateRoomRequest {
			room_id_source: ROOM.into(),
			name: "Lobby".into(),
			icon: None,
			config: ChatRoomConfig::default(),
		};
		block_on(ChatPlatform::create_chat_room(&*self.store, &self.ctx, ROOM.into(), request))
			.unwrap();
	}

	/// Append a message that must take the registered Worker route.
	pub fn send(&self, id: &str) {
		assert_eq!(self.send_route(id), NativeChatSendRoute::UserAction);
	}

	/// Append a message and return the route selected at commit.
	pub fn send_route(&self, id: &str) -> NativeChatSendRoute {
		block_on(self.store.append_user_message(
			&self.ctx.product_id,
			ROOM,
			Some(id.into()),
			ChatMessageBody::Text { text: id.into() },
			None,
			Some(1),
		))
		.unwrap()
		.route
	}

	/// A runtime built after this one, on the same store, not installed yet.
	pub fn next_runtime(&self) -> Arc<ChatUserActions> {
		Arc::new(ChatUserActions::new(Weak::new(), Spawner::for_test(), self.timer.clone()))
	}

	/// Read the stored status of an existing message.
	pub fn status(&self, id: &str) -> ChatMessageStatus {
		block_on(self.store.messages(&self.ctx.product_id, ROOM, None, None))
			.unwrap()
			.into_iter()
			.find(|message| message.message_id == id)
			.unwrap()
			.status
	}

	/// A Worker connection `connection` that registered the room.
	pub fn ready_worker(&self, connection: u64) -> Arc<ScriptedWorker> {
		let worker = Arc::new(ScriptedWorker::default());
		self.actions.link(&self.ctx.product_id, connection, worker.clone());
		assert_eq!(block_on(self.register(connection)), Ok(()));
		worker
	}

	/// Register the room for `connection` through this runtime.
	pub async fn register(
		&self,
		connection: u64,
	) -> Result<(), CallError<latest::HostChatRegisterUserActionsError>> {
		register_in(&self.actions, &self.ctx.product_id, connection).await
	}
}

/// Register the room for `connection` through `actions`, under the room
/// declaration and signing session captured first, as the registration
/// handler does.
pub async fn register_in(
	actions: &Arc<ChatUserActions>,
	product_id: &ProductId,
	connection: u64,
) -> Result<(), CallError<latest::HostChatRegisterUserActionsError>> {
	let scope = actions.registration_scope(product_id, ROOM);
	actions.register(product_id, connection, ROOM, scope).await
}
