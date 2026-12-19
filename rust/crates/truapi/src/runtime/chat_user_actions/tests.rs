mod outbox;

use std::sync::Mutex;

use futures::{channel::oneshot, executor::block_on};
use truapi::latest::{ChatMessageBody, ChatMessageStatus, ChatRoomConfig, ChatUserAction};

use super::*;
use crate::{
	chat_store::NativeChatSendRoute,
	platform::{ChatPlatform, ProductContext},
	test_support::wait_until,
	time::ManualTimer,
};

const ROOM: &str = "lobby";

/// A Worker connection that records each action and answers when the test
/// says.
#[derive(Default)]
struct ScriptedWorker {
	sent: Arc<Mutex<Vec<latest::ProductChatUserActionRequest>>>,
	answers: Arc<Mutex<Vec<oneshot::Sender<Answer>>>>,
}

type Answer =
	Result<latest::ProductChatUserActionResponse, CallError<latest::ProductChatUserActionError>>;

impl ChatUserActionLink for ScriptedWorker {
	fn user_action(
		&self,
		request: latest::ProductChatUserActionRequest,
		session: CancellationToken,
	) -> BoxFuture<'static, Answer> {
		let answers = self.answers.clone();
		let sent = self.sent.clone();
		Box::pin(async move {
			if session.is_cancelled() {
				return Err(CallError::Denied);
			}
			let (answer, answered) = oneshot::channel();
			// The answer slot exists before the test can see the request.
			answers.lock().unwrap().push(answer);
			sent.lock().unwrap().push(request);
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
	fn sent(&self) -> Vec<ChatUserAction> {
		self.sent.lock().unwrap().iter().map(|request| request.action.clone()).collect()
	}

	/// Answer the oldest action not answered yet.
	fn answer(&self, answer: Answer) {
		let waiting = self.answers.lock().unwrap().remove(0);
		waiting.send(answer).expect("the core still waits for the answer");
	}
}

struct Fixture {
	_dir: tempfile::TempDir,
	store: Arc<SqliteChatStore>,
	actions: Arc<ChatUserActions>,
	session: Arc<SessionState>,
	timer: Arc<ManualTimer>,
	ctx: ProductContext,
}

/// A store with a room of the product registered for user actions, sending
/// through a fresh [`ChatUserActions`].
fn fixture() -> Fixture {
	let dir = tempfile::tempdir().unwrap();
	let store = Arc::new(block_on(SqliteChatStore::open(&dir.path().join("chat.sqlite3"))).unwrap());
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
		block_on(fixture.store.register_worker(
			&fixture.ctx.product_id,
			ROOM,
			owner,
			|| true,
			|| true
		)),
		Ok(UserActionRegistration::Registered)
	);
	fixture
}

impl Fixture {
	/// Declare the room again, which ends its registration.
	fn declare_room(&self) {
		let request = latest::HostChatCreateRoomRequest {
			room_id_source: ROOM.into(),
			name: "Lobby".into(),
			icon: None,
			config: ChatRoomConfig::default(),
		};
		block_on(ChatPlatform::create_chat_room(&*self.store, &self.ctx, ROOM.into(), request))
			.unwrap();
	}

	fn send(&self, id: &str) {
		assert_eq!(self.send_route(id), NativeChatSendRoute::UserAction);
	}

	fn send_route(&self, id: &str) -> NativeChatSendRoute {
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
	fn next_runtime(&self) -> Arc<ChatUserActions> {
		Arc::new(ChatUserActions::new(Weak::new(), Spawner::for_test(), self.timer.clone()))
	}

	fn status(&self, id: &str) -> ChatMessageStatus {
		block_on(self.store.messages(&self.ctx.product_id, ROOM, None, None))
			.unwrap()
			.into_iter()
			.find(|message| message.message_id == id)
			.unwrap()
			.status
	}

	/// A Worker connection `connection` that registered the room.
	fn ready_worker(&self, connection: u64) -> Arc<ScriptedWorker> {
		let worker = Arc::new(ScriptedWorker::default());
		self.actions.link(&self.ctx.product_id, connection, worker.clone());
		assert_eq!(block_on(self.actions.register(&self.ctx.product_id, connection, ROOM)), Ok(()));
		worker
	}
}

#[test]
fn an_action_waits_for_a_worker_that_registered_its_room_and_goes_out_once() {
	let fixture = fixture();
	fixture.send("m1");
	let worker = Arc::new(ScriptedWorker::default());
	fixture.actions.link(&fixture.ctx.product_id, 8, worker.clone());
	std::thread::sleep(Duration::from_millis(50));
	assert_eq!(worker.sent(), [], "a Worker that did not register the room has no handler yet");

	assert_eq!(block_on(fixture.actions.register(&fixture.ctx.product_id, 8, ROOM)), Ok(()));
	wait_until(|| worker.sent().len() == 1, "the registered Worker receives the send");
	worker.answer(Ok(latest::ProductChatUserActionResponse::Acknowledged));

	wait_until(|| fixture.status("m1") == ChatMessageStatus::Sent, "a taken send is Sent");
	assert_eq!(worker.sent().len(), 1);
}

#[test]
fn signing_out_ends_the_wait_for_a_worker_even_if_the_same_account_returns() {
	let fixture = fixture();
	fixture.send("m1");
	wait_until(|| fixture.timer.sleeps() >= 1, "the core waits for a Worker");

	fixture.session.clear_session();
	fixture.send("m2");
	fixture.session.set_session(crate::test_support::session_info());
	wait_until(
		|| fixture.status("m2") == ChatMessageStatus::Failed,
		"neither send needs a Worker or a timeout",
	);
	assert_eq!(fixture.status("m1"), ChatMessageStatus::Failed);
}

#[test]
fn a_username_refresh_keeps_the_waiting_action_in_the_same_session() {
	let fixture = fixture();
	fixture.send("m1");
	wait_until(|| fixture.timer.sleeps() >= 1, "the core waits for a Worker");

	let mut refreshed = fixture.session.current().unwrap();
	refreshed.lite_username = Some("updated".into());
	fixture.session.set_session(refreshed);
	let worker = fixture.ready_worker(8);
	wait_until(|| worker.sent().len() == 1, "the same session takes the waiting action");
	worker.answer(Ok(latest::ProductChatUserActionResponse::Acknowledged));
	wait_until(|| fixture.status("m1") == ChatMessageStatus::Sent, "the action settles");
}

#[test]
fn an_unanswered_send_fails_and_is_not_sent_again() {
	let fixture = fixture();
	let worker = fixture.ready_worker(8);
	fixture.send("m1");
	wait_until(|| worker.sent().len() == 1, "the Worker receives the send");

	wait_until(|| fixture.timer.sleeps() >= 2, "the core waits for the answer");
	fixture.timer.advance(SEND_LIMIT);
	fixture.send("m2");
	wait_until(|| worker.sent().len() == 2, "the next action goes out after the timeout");

	wait_until(
		|| fixture.status("m1") == ChatMessageStatus::Failed,
		"a send with a lost answer shows that it did not go through",
	);
	assert_eq!(
		worker.sent(),
		[
			ChatUserAction::NewMessage {
				body: ChatMessageBody::Text { text: "m1".into() },
				reply_to: None,
				message_id: Some("m1".into()),
				timestamp: Some(1),
			},
			ChatUserAction::NewMessage {
				body: ChatMessageBody::Text { text: "m2".into() },
				reply_to: None,
				message_id: Some("m2".into()),
				timestamp: Some(1),
			},
		],
		"the lost send is not sent a second time"
	);
}

#[test]
fn an_action_no_worker_takes_in_time_fails() {
	let fixture = fixture();
	fixture.send("m1");

	wait_until(|| fixture.timer.sleeps() >= 1, "the core waits for a Worker");
	fixture.timer.advance(WORKER_READY_LIMIT);

	wait_until(|| fixture.status("m1") == ChatMessageStatus::Failed, "an unsent message fails");
}

#[test]
fn a_follow_up_goes_out_only_after_the_answer_to_the_send() {
	let fixture = fixture();
	let worker = fixture.ready_worker(8);
	fixture.send("m1");
	block_on(fixture.store.edit_user_message(
		&fixture.ctx.product_id,
		ROOM,
		"m1",
		ChatMessageBody::Text { text: "edited".into() },
		Some(2),
	))
	.unwrap();
	wait_until(|| worker.sent().len() == 1, "the send goes out");
	std::thread::sleep(Duration::from_millis(50));
	assert_eq!(worker.sent().len(), 1, "the edit waits for the answer to the send");

	worker.answer(Ok(latest::ProductChatUserActionResponse::Acknowledged));

	wait_until(|| worker.sent().len() == 2, "the edit follows");
	assert_eq!(
		worker.sent()[1],
		ChatUserAction::EditMessage {
			message_id: "m1".into(),
			body: ChatMessageBody::Text { text: "edited".into() },
		}
	);
}

#[test]
fn only_a_worker_registers_a_room_of_its_product_in_a_host_with_a_store() {
	// Only Worker connections take user actions. A room another execution
	// registered would hold the user's messages for no one, so such a
	// registration leaves the room on the `MessagePosted` route.
	let fixture = fixture();
	fixture.declare_room();
	let storeless = ChatUserActions::new(Weak::new(), Spawner::for_test(), fixture.timer.clone());
	fixture.actions.link(&fixture.ctx.product_id, 8, Arc::new(ScriptedWorker::default()));
	let register = |actions: &ChatUserActions, connection, room_id| {
		block_on(actions.register(&fixture.ctx.product_id, connection, room_id))
	};

	assert_eq!(
		[
			register(&fixture.actions, 8, "elsewhere"),
			register(&storeless, 8, ROOM),
			register(&fixture.actions, 9, ROOM),
		],
		[
			Err(CallError::Domain(latest::HostChatRegisterUserActionsError::UnknownRoom)),
			Err(CallError::Unsupported),
			Err(CallError::Unsupported),
		]
	);
	let sent = block_on(fixture.store.append_user_message(
		&fixture.ctx.product_id,
		ROOM,
		None,
		ChatMessageBody::Text { text: "hello".into() },
		None,
		None,
	))
	.unwrap();
	assert_eq!(sent.route, NativeChatSendRoute::MessagePosted);
}

#[test]
fn two_refused_edits_leave_the_body_the_product_took() {
	let fixture = fixture();
	let worker = fixture.ready_worker(8);
	fixture.send("m1");
	for (text, at) in [("second", 2), ("third", 3)] {
		block_on(fixture.store.edit_user_message(
			&fixture.ctx.product_id,
			ROOM,
			"m1",
			ChatMessageBody::Text { text: text.into() },
			Some(at),
		))
		.unwrap();
	}
	let refused = || {
		Err(CallError::Domain(latest::ProductChatUserActionError::Rejected {
			reason: "no edits".into(),
		}))
	};

	wait_until(|| worker.sent().len() == 1, "the send goes out");
	worker.answer(Ok(latest::ProductChatUserActionResponse::Acknowledged));
	wait_until(|| worker.sent().len() == 2, "the first edit goes out");
	worker.answer(refused());
	wait_until(|| worker.sent().len() == 3, "the second edit goes out");
	worker.answer(refused());

	let body = || {
		block_on(fixture.store.messages(&fixture.ctx.product_id, ROOM, None, None)).unwrap()[0]
			.body
			.clone()
	};
	wait_until(
		|| body() == ChatMessageBody::Text { text: "m1".into() },
		"both refused edits are undone",
	);
}

#[test]
fn the_worker_that_registered_a_room_last_takes_its_actions() {
	// While a Worker restarts, the old and the new connection can both be up.
	// The handler the product set last is the one that answers.
	let fixture = fixture();
	let older = fixture.ready_worker(8);
	let newer = fixture.ready_worker(9);
	fixture.send("m1");
	wait_until(|| newer.sent().len() == 1, "the last registration takes the send");
	newer.answer(Ok(latest::ProductChatUserActionResponse::Acknowledged));

	assert_eq!(block_on(fixture.actions.register(&fixture.ctx.product_id, 8, ROOM)), Ok(()));
	fixture.send("m2");
	wait_until(|| older.sent().len() == 1, "registering again takes the room back");

	assert_eq!((older.sent().len(), newer.sent().len()), (1, 1));
}

#[test]
fn a_runtime_that_replaces_a_stopped_one_takes_a_room_once_its_worker_registers_it() {
	// The host drops its runtime and builds another on the same long-lived
	// store. The store must neither send into the stopped runtime nor keep
	// the new one from registering, and the new one sends only for rooms its
	// own Worker registered.
	let mut fixture = fixture();
	let stopped_worker = fixture.ready_worker(8);
	let next = fixture.next_runtime();
	drop(std::mem::replace(&mut fixture.actions, next));

	let while_stopped = fixture.send_route("m1");
	assert!(
		fixture.actions.install(fixture.store.clone(), fixture.session.clone()),
		"the next runtime takes the store"
	);
	let before_registration = fixture.send_route("m2");
	let worker = fixture.ready_worker(9);
	fixture.send("m3");
	wait_until(|| worker.sent().len() == 1, "the next runtime's Worker takes the send");

	assert_eq!(
		(while_stopped, before_registration, stopped_worker.sent().len()),
		(NativeChatSendRoute::MessagePosted, NativeChatSendRoute::MessagePosted, 0)
	);
}

#[test]
fn a_replaced_runtime_settles_its_own_actions_and_takes_no_new_ones() {
	// Both runtimes live for a while, as when the host builds the next one
	// before the last one has finished.
	let mut fixture = fixture();
	let replaced_worker = fixture.ready_worker(8);
	fixture.send("m1");
	wait_until(|| replaced_worker.sent().len() == 1, "the first runtime sends its action");
	let next = fixture.next_runtime();
	assert!(
		next.install(fixture.store.clone(), fixture.session.clone()),
		"the next runtime takes the store"
	);
	let replaced = std::mem::replace(&mut fixture.actions, next);

	replaced_worker.answer(Ok(latest::ProductChatUserActionResponse::Acknowledged));
	wait_until(|| fixture.status("m1") == ChatMessageStatus::Sent, "the late answer still counts");
	let registration = block_on(replaced.register(&fixture.ctx.product_id, 8, ROOM));
	let unregistered = fixture.send_route("m2");
	let worker = fixture.ready_worker(9);
	drop(replaced);
	fixture.send("m3");
	wait_until(|| worker.sent().len() == 1, "the next runtime keeps the store");

	assert_eq!(
		(registration, unregistered, replaced_worker.sent().len()),
		(Err(CallError::Unsupported), NativeChatSendRoute::MessagePosted, 1)
	);
}

#[test]
fn shutdown_releases_the_store_while_a_sender_waits_for_an_answer() {
	let fixture = fixture();
	let worker = fixture.ready_worker(8);
	fixture.send("m1");
	wait_until(|| worker.sent().len() == 1, "the send goes out before shutdown");
	fixture.actions.release();
	assert_eq!(fixture.send_route("m2"), NativeChatSendRoute::MessagePosted);
	worker.answer(Ok(latest::ProductChatUserActionResponse::Acknowledged));
	wait_until(|| fixture.status("m1") == ChatMessageStatus::Sent, "the sent action still settles");
}

#[test]
fn a_replaced_runtime_refuses_the_actions_it_has_not_sent() {
	// The host builds the next runtime while an action of the last one is on
	// its way and another waits behind it. The last runtime's Worker restarts
	// meanwhile: its old connection still holds the room and its new one
	// cannot register it. The sent action still settles; the waiting one
	// reaches no Worker of either runtime and fails.
	let mut fixture = fixture();
	let old_connection = fixture.ready_worker(8);
	fixture.send("m1");
	fixture.send("m2");
	wait_until(|| old_connection.sent().len() == 1, "the first send goes out");
	let next = fixture.next_runtime();
	assert!(
		next.install(fixture.store.clone(), fixture.session.clone()),
		"the next runtime takes the store"
	);
	let replaced = std::mem::replace(&mut fixture.actions, next);
	let new_connection = Arc::new(ScriptedWorker::default());
	replaced.link(&fixture.ctx.product_id, 10, new_connection.clone());
	let reconnected = block_on(replaced.register(&fixture.ctx.product_id, 10, ROOM));
	let next_worker = fixture.ready_worker(9);

	old_connection.answer(Ok(latest::ProductChatUserActionResponse::Acknowledged));

	wait_until(|| fixture.status("m2") == ChatMessageStatus::Failed, "the waiting send fails");
	assert_eq!(
		(
			reconnected,
			fixture.status("m1"),
			old_connection.sent().len(),
			new_connection.sent().len(),
			next_worker.sent().len()
		),
		(Err(CallError::Unsupported), ChatMessageStatus::Sent, 1, 0, 0)
	);
}
