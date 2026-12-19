//! A room whose product keeps its messages: nothing of it reaches the
//! database, its open screen shows what the product gives, and the user's
//! actions go to the product only while the room keeps its messages there.

mod outbox;
mod ownership;
mod recovery;
mod worker;

use std::{
	sync::atomic::{AtomicBool, Ordering},
	task::Poll,
};

use futures::{
	channel::oneshot,
	future::{self, BoxFuture},
};
use truapi::{
	CallError,
	latest::{
		ChatPageAnchor, ChatReactionDetail, ChatReplyPreview, ChatUserAction, HostPlatform,
		ProductChatMessagesQueryRequest, ProductChatMessagesQueryResponse, ProductChatQueryError,
		ProductChatReactionsQueryRequest, ProductChatReactionsQueryResponse,
		ProductChatUserActionError, ProductChatUserActionRequest, ProductChatUserActionResponse,
	},
};

use super::*;
use crate::{
	WorkerState,
	chat_store::product_rooms::{
		ProductRoomEvent, WindowCacheEntry, WindowLimits, open_product_room,
	},
	host_logic::chat_rooms::{ChatOutboxFailure, ChatOutboxStatus, ChatOutboxStep},
	platform::HostInfo,
	runtime::{ChatUserActionLink, ChatUserActions, RuntimeServices, WorkerHold},
	test_support::{self, wait_until},
	time::ManualTimer,
};

const PRODUCT_SOURCE: ChatRoomConfig =
	ChatRoomConfig { product_source: true, reaction_details: false };

fn kept_room() -> (tempfile::TempDir, SqliteChatStore, ProductContext, u32) {
	let (dir, _path, store) = open_store();
	let ctx = product_ctx("example.dot");
	assert_eq!(
		create_room(&store, &ctx, ROOM, PRODUCT_SOURCE),
		Ok(ChatRoomRegistrationStatus::New)
	);
	let generation = room(&store, &ctx, ROOM).unwrap().config_generation;
	(dir, store, ctx, generation)
}

fn key(ctx: &ProductContext) -> ProductRoomKey {
	ProductRoomKey { product_id: ctx.product_id.clone(), room_id: ROOM.into() }
}

fn contact(id: &str) -> ChatMessage {
	ChatMessage { status: ChatMessageStatus::Delivered, ..message(id, "contact", "hi") }
}

fn page(messages: Vec<ChatMessage>) -> ProductRoomPageAnswer {
	Ok(ProductChatMessagesQueryResponse { messages, next: None })
}

fn finish<T>(request: impl Future<Output = T>) -> T {
	test_support::finish(test_support::ANSWER_WAIT, request)
}

/// A product that answers each page and each action as the test scripted.
#[derive(Default)]
struct ScriptedProduct {
	pages: Mutex<Vec<ProductRoomPageAnswer>>,
	pending_page: Mutex<Option<oneshot::Receiver<ProductRoomPageAnswer>>>,
	pending_action: Mutex<Option<oneshot::Receiver<ProductRoomActionAnswer>>>,
	answers: Mutex<Vec<ProductRoomActionAnswer>>,
	asked: Mutex<Vec<ProductChatMessagesQueryRequest>>,
	acted: Mutex<Vec<(u32, ChatUserAction)>>,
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

/// What the screen of a room was shown.
#[derive(Default)]
struct Screen {
	windows: Mutex<Vec<NativeProductRoomWindow>>,
	closed: AtomicBool,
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
	fn last(&self) -> Option<NativeProductRoomWindow> {
		self.windows.lock().unwrap().last().cloned()
	}

	fn ids(&self) -> Vec<String> {
		self.last()
			.map(|window| {
				window.messages.into_iter().map(|shown| shown.message.message_id).collect()
			})
			.unwrap_or_default()
	}

	fn ready(&self) -> bool {
		self.last()
			.is_some_and(|window| window.readiness == NativeProductRoomReadiness::Ready)
	}
}

fn open(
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

#[test]
fn a_feed_update_of_a_product_kept_room_reaches_its_screen_not_the_database() {
	let (_dir, store, ctx, _) = kept_room();
	let mut events = store.product_rooms().open(key(&ctx), Arc::default());
	let revision = block_on(store.commit_revision()).unwrap();

	assert_eq!(
		update(&store, &ctx, ROOM, new_message("m1", "contact", "hi")),
		Ok(ChatFeedOutcome::Applied)
	);

	assert_eq!(
		test_support::next(&mut events),
		Some(ProductRoomEvent::Feed(Box::new(new_message("m1", "contact", "hi"))))
	);
	assert!(messages(&store, &ctx, ROOM).is_empty(), "the database keeps no message of the room");
	assert_eq!(block_on(store.commit_revision()).unwrap(), revision);
}

#[test]
fn a_source_change_after_the_room_check_cannot_admit_a_post_or_a_user_preview() {
	let (_dir, store, ctx, _) = kept_room();
	let other = store.clone();
	let preview = HostChatSetRoomPreviewRequest {
		room_id: ROOM.into(),
		preview: ChatRoomPreview {
			last_message: Some(ChatPreviewMessage {
				message_id: "mine".into(),
				origin: ChatMessageOrigin { participant_id: "user".into() },
				timestamp: 1,
				body: ChatMessageBody::Text { text: "hello".into() },
				status: ChatMessageStatus::Sent,
				reply_to: None,
				edited_at: None,
				request: false,
			}),
			..room_preview(Some(ChatRoomBadge::UnreadCount { count: 7 }))
		},
	};
	let snapshot = || {
		(
			room(&store, &ctx, ROOM).unwrap(),
			messages(&store, &ctx, ROOM),
			finish(store.badge_projection()).unwrap(),
			finish(store.commit_revision()).unwrap(),
		)
	};
	let checked = || finish(store.chat_room(&ctx, ROOM.into())).unwrap();
	assert_eq!(checked(), ChatRoomState::Hosted { config: PRODUCT_SOURCE });
	let set_preview = store.set_chat_room_preview(&ctx, preview);
	create_room(&other, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	let before = snapshot();
	assert_eq!(finish(set_preview), Err(store_error(ChatStoreError::HostStoredRoom)));
	assert_eq!(snapshot(), before, "the user preview and its badge must not reach the room");

	assert_eq!(checked(), ChatRoomState::Hosted { config: ChatRoomConfig::default() });
	let post = store.post_chat_message(
		&ctx,
		HostChatPostMessageRequest {
			room_id: ROOM.into(),
			payload: ChatMessageContent::Text { text: "stale".into() },
			alt: None,
		},
	);
	create_room(&other, &ctx, ROOM, PRODUCT_SOURCE).unwrap();
	let before = snapshot();
	assert_eq!(
		finish(post),
		Err(HostChatPostMessageError::Unknown {
			reason: ChatStoreError::ProductStoredRoom.to_string()
		})
	);
	assert_eq!(snapshot(), before, "a rejected post changes neither history nor unread counts");
}

#[test]
fn the_user_writes_nothing_of_a_product_kept_room_to_the_database() {
	let (_dir, store, ctx, _) = kept_room();
	let appended = block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		None,
		ChatMessageBody::Text { text: "hi".into() },
		None,
		None,
	));
	assert_eq!(appended.map(|sent| sent.route), Err(ChatStoreError::ProductStoredRoom));
	assert_eq!(
		block_on(store.mark_room_seen(&ctx.product_id, ROOM, None)).map(|_| ()),
		Err(ChatStoreError::ProductStoredRoom)
	);
}

// A new configuration can move the messages of the room to the host, so the
// page kept of the old one goes and the open screen starts again.
#[test]
fn a_new_configuration_restarts_the_open_screens_and_drops_the_kept_page() {
	let (_dir, store, ctx, generation) = kept_room();
	let entry = WindowCacheEntry { messages: vec![contact("m1")], seen: None, reported_seen: None };
	store.product_rooms().keep(key(&ctx), generation, entry, &Default::default());
	let mut events = store.product_rooms().open(key(&ctx), Arc::default());

	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();

	assert_eq!(test_support::next(&mut events), Some(ProductRoomEvent::Reset));
	assert_eq!(store.product_rooms().kept(&key(&ctx), generation), None);
}

#[test]
fn an_open_room_shows_the_newest_page_then_live_messages_and_keeps_none() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().push(page(vec![contact("m1"), contact("m2")]));
	let (_room, screen) = open(&store, &ctx, &product);

	wait_until(|| screen.ready() && screen.ids() == ["m1", "m2"], "the newest page shows");
	assert_eq!(
		product.asked.lock().unwrap().clone(),
		[ProductChatMessagesQueryRequest {
			room_id: ROOM.into(),
			anchor: ChatPageAnchor::Before { cursor: None },
			page_size: WindowLimits::SCREEN.page_size,
		}]
	);
	let unread: Vec<bool> =
		screen.last().unwrap().messages.iter().map(|shown| shown.unread).collect();
	assert_eq!(unread, [true, true], "opening the room marks nothing seen");

	update(&store, &ctx, ROOM, ChatFeedUpdate::New(contact("m3"))).unwrap();
	wait_until(|| screen.ids() == ["m1", "m2", "m3"], "a live message shows last");
	assert!(messages(&store, &ctx, ROOM).is_empty(), "the database keeps no message of the room");
}

// The product keeps the message, so the one it created is the message the
// user sent. One it only acknowledged shows once its feed brings it.
#[test]
fn a_message_the_product_created_shows_and_an_acknowledged_one_waits_for_the_feed() {
	let (_dir, store, ctx, generation) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().push(page(Vec::new()));
	let created = message("created", "user", "hello");
	product.answers.lock().unwrap().extend([
		Ok(ProductChatUserActionResponse::MessageCreated(created)),
		Ok(ProductChatUserActionResponse::Acknowledged),
	]);
	let (room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ready(), "the newest page shows");

	assert_eq!(
		block_on(room.send_text("hello".into(), None)),
		NativeProductRoomActionOutcome::Done
	);
	wait_until(|| screen.ids() == ["created"], "the created message shows");
	assert_eq!(
		block_on(room.send_text("again".into(), None)),
		NativeProductRoomActionOutcome::Done
	);
	assert_eq!(screen.ids(), ["created"]);

	let acted = product.acted.lock().unwrap().clone();
	assert_eq!(acted.len(), 2);
	for (acted_generation, action) in acted {
		assert_eq!(acted_generation, generation, "each action names the configuration it saw");
		let ChatUserAction::NewMessage { message_id, timestamp, .. } = action else {
			panic!("a text the user sends is a new message");
		};
		assert!(message_id.is_some() && timestamp.is_some(), "the host chose its id and time");
	}
}

#[test]
fn an_empty_first_page_cannot_erase_a_send_the_worker_already_confirmed() {
	use crate::chat_store::product_rooms;

	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	assert!(actions.install(store.clone(), signed_in()), "the runtime owns the chat store");
	let worker = Arc::new(AnsweringWorker::default());
	let (answer, request) = oneshot::channel();
	*worker.pending_page.lock().unwrap() = Some(request);
	actions.link(&ctx.product_id, 8, worker.clone());
	actions.product_rooms_ready(&ctx.product_id, [8]);
	let screen = Arc::new(Screen::default());
	let room = finish(product_rooms::open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	test_support::wait_until(
		|| !worker.pages.lock().unwrap().is_empty(),
		"the Worker owes the first page",
	);

	let created = message("mine", "user", "hello");
	let (confirm, action) = oneshot::channel();
	*worker.pending_action.lock().unwrap() = Some(action);
	confirm
		.send(Ok(ProductChatUserActionResponse::MessageCreated(created.clone())))
		.unwrap();
	assert_eq!(finish(room.send_text("hello".into(), None)), NativeProductRoomActionOutcome::Done);
	test_support::wait_until(|| screen.ids() == ["mine"], "the send shows before history arrives");
	room.reload();
	answer.send(page(Vec::new())).unwrap();
	test_support::wait_until(|| screen.ready(), "the older snapshot arrived");
	assert_eq!(screen.ids(), ["mine"]);
	assert_eq!(worker.pages.lock().unwrap().len(), 1, "reload shares the pending query");
	assert_eq!(store.product_rooms().kept(&key(&ctx), generation).unwrap().messages, [created]);
}

#[test]
fn a_late_first_page_supplies_history_without_undoing_live_changes() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	let (answer, request) = oneshot::channel();
	*product.pending_page.lock().unwrap() = Some(request);
	let (room, screen) = open(&store, &ctx, &product);
	test_support::wait_until(
		|| !product.asked.lock().unwrap().is_empty(),
		"the first query is in flight",
	);
	let mut edited = contact("edit");
	edited.body = ChatMessageBody::Text { text: "after".into() };
	edited.edited_at = Some(9);
	for change in [
		ChatFeedUpdate::Deleted { message_id: "deleted".into() },
		ChatFeedUpdate::Edited {
			message_id: "edit".into(),
			body: edited.body.clone(),
			edited_at: 9,
		},
		ChatFeedUpdate::New(contact("overlap")),
		ChatFeedUpdate::New(contact("live")),
	] {
		update(&store, &ctx, ROOM, change).unwrap();
	}
	test_support::wait_until(|| screen.ids() == ["overlap", "live"], "the feed reached the screen");
	room.mark_seen(vec!["overlap".into()]);
	answer
		.send(Ok(ProductChatMessagesQueryResponse {
			messages: vec![contact("deleted"), contact("edit"), contact("overlap")],
			next: Some("earlier".into()),
		}))
		.unwrap();
	test_support::wait_until(|| screen.ready(), "the first page arrived");
	assert_eq!(screen.ids(), ["edit", "overlap", "live"]);
	let shown = screen.last().unwrap();
	assert_eq!(shown.messages[0].message, edited);
	let unread: Vec<bool> = shown.messages.iter().map(|entry| entry.unread).collect();
	assert_eq!(unread, [false, false, true]);
	product.pages.lock().unwrap().push(page(vec![contact("older")]));
	assert_eq!(finish(room.load_older()), NativeProductRoomPage::Added { count: 1 });
	assert_eq!(
		product.asked.lock().unwrap().last().unwrap().anchor,
		ChatPageAnchor::Before { cursor: Some("earlier".into()) }
	);
}

// A window paged far back holds no newest message, so the message the user
// sends from it would not show. The window shows the newest page first.
#[test]
fn a_message_sent_from_a_window_away_from_the_newest_messages_shows_with_the_newest_page() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	let page_size = WindowLimits::SCREEN.page_size as usize;
	let pages_past_the_limit = WindowLimits::SCREEN.window_limit / page_size + 1;
	let history: Vec<ChatMessage> = (0..page_size * (pages_past_the_limit + 1))
		.map(|n| contact(&format!("m{n}")))
		.collect();
	{
		let mut pages = product.pages.lock().unwrap();
		for (index, chunk) in history.rchunks(page_size).enumerate() {
			let next = (index < pages_past_the_limit).then(|| format!("cursor-{index}"));
			pages.push(Ok(ProductChatMessagesQueryResponse { messages: chunk.to_vec(), next }));
		}
	}
	let (room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ready(), "the newest page shows");
	for _ in 0..pages_past_the_limit {
		assert!(matches!(block_on(room.load_older()), NativeProductRoomPage::Added { .. }));
	}
	wait_until(
		|| screen.last().unwrap().newer == NativeProductRoomEdge::More,
		"the window left the newest messages",
	);

	let newest = history[history.len() - page_size..].to_vec();
	product.pages.lock().unwrap().push(page(newest));
	let created = message("created", "user", "hello");
	product
		.answers
		.lock()
		.unwrap()
		.push(Ok(ProductChatUserActionResponse::MessageCreated(created)));

	assert_eq!(
		block_on(room.send_text("hello".into(), None)),
		NativeProductRoomActionOutcome::Done
	);
	wait_until(
		|| screen.ids().last().map(String::as_str) == Some("created"),
		"the sent message shows",
	);
	assert_eq!(screen.last().unwrap().newer, NativeProductRoomEdge::End);
	assert_eq!(
		product.asked.lock().unwrap().last().map(|request| request.anchor.clone()),
		Some(ChatPageAnchor::Before { cursor: None }),
		"the window asked the newest page again"
	);
}

#[test]
fn a_refused_edit_is_undone_and_carries_the_reason_of_the_product() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().push(page(vec![message("m1", "user", "before")]));
	product.answers.lock().unwrap().push(Err(CallError::Domain(
		ProductChatUserActionError::Rejected { reason: "not now".into() },
	)));
	let (room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ids() == ["m1"], "the newest page shows");

	assert_eq!(
		block_on(room.edit("m1".into(), "after".into())),
		NativeProductRoomActionOutcome::Refused { reason: Some("not now".into()) }
	);
	let before = ChatMessageBody::Text { text: "before".into() };
	wait_until(
		|| screen.last().unwrap().messages[0].message.body == before,
		"the screen shows the message as before the edit",
	);
}

/// The id, status and outbox status of each message the screen shows last.
fn shown_outbox(screen: &Screen) -> Vec<(String, ChatMessageStatus, Option<ChatOutboxStatus>)> {
	let messages = screen.last().map(|window| window.messages).unwrap_or_default();
	messages
		.into_iter()
		.map(|shown| (shown.message.message_id, shown.message.status, shown.outbox))
		.collect()
}

// What the user sent shows at once, after the newest page, until the product
// has it: on its way, then why it failed and whether a retry can help. A
// message of another account never shows, and one the user discards goes.
#[test]
fn the_window_shows_the_outbox_of_the_signed_in_account() {
	const ACCOUNT: [u8; 32] = [7; 32];
	let (_dir, store, ctx, _) = kept_room();
	let session = crate::host_logic::session::SessionState::new();
	session.set_session(outbox_session(ACCOUNT));
	let _binding = store.bind_outbox(session.clone(), &Spawner::for_test());
	let text = |text: &str| ChatMessageBody::Text { text: text.into() };
	let enqueue = |account: &[u8; 32], label: &str| {
		block_on(store.enqueue_product_message(account, &ctx.product_id, ROOM, text(label), None))
			.expect("the message waits in the outbox")
	};
	let mine = enqueue(&ACCOUNT, "mine");
	enqueue(&[9; 32], "theirs");
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().push(page(vec![contact("m1")]));
	let (_room, screen) = open(&store, &ctx, &product);
	let mine_id = mine.message_id.as_str();
	wait_until(
		|| screen.ready() && screen.ids() == ["m1", mine_id],
		"the waiting message shows after the newest page",
	);
	let waiting = shown_outbox(&screen);
	session.clear_session();
	wait_until(|| screen.ids() == ["m1"], "signing out hides the pending message");
	session.set_session(outbox_session(ACCOUNT));
	wait_until(|| screen.ids() == ["m1", mine_id], "signing in restores the pending message");

	let next = block_on(store.outbox_next(&ACCOUNT, &ctx.product_id, ROOM))
		.unwrap()
		.expect("the message waits");
	let gave_up = ChatOutboxStep::GaveUp { reason: "no answer" };
	block_on(store.settle_outbox_action(&ctx.product_id, ROOM, next, gave_up, &Default::default()))
		.unwrap();
	let failed = ChatOutboxStatus::Failed { failure: ChatOutboxFailure::GaveUp, retryable: true };
	wait_until(
		|| {
			shown_outbox(&screen)
				.last()
				.is_some_and(|shown| shown.2.as_ref() == Some(&failed))
		},
		"the failed message shows why",
	);
	let native = NativeChatStore { store: Arc::new(store.clone()), revisions: Mutex::default() };
	let discarded = block_on(native.discard_outbox_message(
		ctx.product_id.clone(),
		ROOM.into(),
		mine.message_id.clone(),
	));
	wait_until(|| screen.ids() == ["m1"], "the discarded message goes");

	assert_eq!(
		(waiting, discarded),
		(
			vec![
				("m1".to_owned(), ChatMessageStatus::Delivered, None),
				(
					mine.message_id.clone(),
					ChatMessageStatus::Preparing,
					Some(ChatOutboxStatus::Sending)
				),
			],
			Ok(true),
		)
	);
}

#[test]
fn a_receipt_during_an_edit_survives_refusal_and_the_cached_page_never_shows_the_draft() {
	let (_dir, store, ctx, generation) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	let mut sent = message("mine", "user", "original");
	product.pages.lock().unwrap().push(page(vec![sent.clone()]));
	let (answer, pending) = oneshot::channel();
	*product.pending_action.lock().unwrap() = Some(pending);
	let (room, screen) = open(&store, &ctx, &product);
	test_support::wait_until(|| screen.ready(), "the first page shows");
	let mut edit = Box::pin(room.edit("mine".into(), "draft".into()));
	block_on(async {
		assert!(futures::poll!(&mut edit).is_pending(), "the Worker has not decided the edit");
	});
	update(
		&store,
		&ctx,
		ROOM,
		ChatFeedUpdate::StatusChanged {
			message_id: "mine".into(),
			status: ChatMessageStatus::Read,
		},
	)
	.unwrap();
	sent.status = ChatMessageStatus::Read;
	let shown = || screen.last().unwrap().messages[0].message.clone();
	test_support::wait_until(|| shown().status == ChatMessageStatus::Read, "the receipt arrived");
	assert_eq!(shown().body, ChatMessageBody::Text { text: "draft".into() });
	let cached = || store.product_rooms().kept(&key(&ctx), generation).unwrap().messages;
	assert_eq!(cached(), [sent.clone()]);
	answer
		.send(Err(CallError::Domain(ProductChatUserActionError::NotAvailable)))
		.unwrap();
	assert!(
		matches!(finish(edit), NativeProductRoomActionOutcome::Refused { .. }),
		"the Worker refused the edit"
	);
	test_support::wait_until(|| shown() == sent, "only the draft disappeared");
	assert_eq!(cached(), [sent]);
}

#[test]
fn a_deleted_quote_is_distinct_from_other_refusals_of_a_reply() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().push(page(Vec::new()));
	product.answers.lock().unwrap().extend([
		Err(CallError::Domain(ProductChatUserActionError::UnknownMessage)),
		Err(CallError::Domain(ProductChatUserActionError::Rejected { reason: "busy".into() })),
	]);
	let (room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ready(), "the product is ready to answer");
	let reply = || finish(room.send_text("draft".into(), Some("quote".into())));
	assert_eq!(reply(), NativeProductRoomActionOutcome::QuoteUnavailable);
	assert_eq!(reply(), NativeProductRoomActionOutcome::Refused { reason: Some("busy".into()) });
}

#[test]
fn reactions_and_deletes_go_to_the_product_once_even_when_the_answer_is_lost() {
	let (_dir, store, ctx, generation) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().push(page(vec![message("mine", "user", "hello")]));
	product.answers.lock().unwrap().extend([
		Ok(ProductChatUserActionResponse::Acknowledged),
		Ok(ProductChatUserActionResponse::Acknowledged),
		Err(CallError::Cancelled),
	]);
	let (room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ready(), "the message is in the window");
	for _ in 0..2 {
		assert_eq!(
			finish(room.toggle_reaction("mine".into(), "👍".into())),
			NativeProductRoomActionOutcome::Done
		);
	}
	assert_eq!(finish(room.delete("mine".into())), NativeProductRoomActionOutcome::Unknown);
	assert_eq!(screen.ids(), ["mine"], "only a confirmed delete removes the message");
	let deleted = ChatFeedUpdate::Deleted { message_id: "mine".into() };
	assert_eq!(update(&store, &ctx, ROOM, deleted), Ok(ChatFeedOutcome::Applied));
	wait_until(|| screen.ids().is_empty(), "the feed confirms the delete");
	let expected = [
		ChatUserAction::ReactionPlaced { message_id: "mine".into(), emoji: "👍".into() },
		ChatUserAction::ReactionRemoved { message_id: "mine".into(), emoji: "👍".into() },
		ChatUserAction::DeleteMessage { message_id: "mine".into() },
	];
	assert_eq!(*product.acted.lock().unwrap(), expected.map(|action| (generation, action)));
}

#[test]
fn a_room_that_moves_its_messages_to_the_host_closes_its_screen() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().push(page(vec![contact("m1")]));
	let (_room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ready(), "the newest page shows");

	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();

	wait_until(|| screen.closed.load(Ordering::SeqCst), "the screen hears the room moved");
}

// The screen draws the window again only when it changed: a seen mark that
// is no news would otherwise draw it again, and a screen that reports the
// messages it shows after each draw would never stop.
#[test]
fn a_seen_mark_that_is_no_news_does_not_draw_the_window_again() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().push(page(vec![contact("m1")]));
	let (room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ready(), "the newest page shows");
	room.mark_seen(vec!["m1".into()]);
	wait_until(
		|| product.acted.lock().unwrap().len() == 1 && !screen.last().unwrap().messages[0].unread,
		"the product hears the seen mark and the screen shows it",
	);
	let drawn = screen.windows.lock().unwrap().len();

	room.mark_seen(vec!["m1".into()]);
	room.mark_seen(vec!["m1".into()]);
	update(&store, &ctx, ROOM, ChatFeedUpdate::New(contact("m2"))).unwrap();
	wait_until(|| screen.ids() == ["m1", "m2"], "a live message shows");

	assert_eq!(screen.windows.lock().unwrap().len(), drawn + 1, "only the live message drew");
	assert_eq!(product.acted.lock().unwrap().len(), 1, "a seen mark that is no news is not sent");
}

#[test]
fn closing_while_a_jump_waits_for_the_newest_page_never_lands_on_a_cached_quote() {
	let (_dir, store, ctx, generation) = kept_room();
	let entry = WindowCacheEntry { messages: vec![contact("m1")], seen: None, reported_seen: None };
	store.product_rooms().keep(key(&ctx), generation, entry, &Default::default());
	let product = Arc::new(ScriptedProduct::default());
	let (answer, page_request) = oneshot::channel();
	*product.pending_page.lock().unwrap() = Some(page_request);
	let (room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ids() == ["m1"], "the cached quote shows while the product loads");
	block_on(async {
		let mut jump = std::pin::pin!(room.jump_to("m1".into()));
		assert!(futures::poll!(&mut jump).is_pending(), "a cached page is not final");
		room.close_room();
		assert_eq!(futures::poll!(&mut jump), Poll::Ready(false));
	});
	drop(answer);
}

#[test]
fn closing_cancels_the_page_of_a_jump_already_in_progress() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().push(Ok(ProductChatMessagesQueryResponse {
		messages: vec![contact("reply")],
		next: Some("older".into()),
	}));
	let (room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ready(), "the newest page shows");
	let (answer, request) = oneshot::channel();
	*product.pending_page.lock().unwrap() = Some(request);
	block_on(async {
		let mut jump = std::pin::pin!(room.jump_to("quote".into()));
		assert!(futures::poll!(&mut jump).is_pending(), "the older page has not arrived");
		assert_eq!(product.asked.lock().unwrap().len(), 2);
		room.close_room();
		assert_eq!(futures::poll!(&mut jump), Poll::Ready(false));
	});
	assert!(answer.is_canceled(), "the product no longer owes the screen a page");
}

#[test]
fn jumping_to_an_older_quote_marks_only_through_the_newest_visible_message() {
	let (_dir, store, ctx, generation) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	let quoted = contact("quoted");
	let mut reply = contact("reply");
	reply.reply = Some(ChatReply {
		message_id: quoted.message_id.clone(),
		preview: Some(ChatReplyPreview {
			origin: quoted.origin.clone(),
			body: quoted.body.clone(),
		}),
	});
	product.pages.lock().unwrap().extend([
		Ok(ProductChatMessagesQueryResponse {
			messages: vec![reply.clone()],
			next: Some("older".into()),
		}),
		page(vec![quoted, contact("middle")]),
	]);
	let (room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ready(), "the reply shows without loading the quoted message");
	assert_eq!(screen.last().unwrap().messages[0].message, reply);
	assert!(finish(room.jump_to("quoted".into())), "the quote is on the preceding page");
	assert_eq!(
		product.asked.lock().unwrap().last().unwrap().anchor,
		ChatPageAnchor::Before { cursor: Some("older".into()) }
	);
	wait_until(|| screen.ids() == ["quoted", "middle", "reply"], "the quote is in the window");
	assert!(
		screen.last().unwrap().messages.iter().all(|entry| entry.unread),
		"paging is not reading"
	);
	room.mark_seen(vec!["middle".into(), "quoted".into(), "unknown".into()]);
	wait_until(
		|| !product.acted.lock().unwrap().is_empty() && !screen.last().unwrap().messages[1].unread,
		"the visible range reaches the product and screen",
	);
	assert_eq!(
		*product.acted.lock().unwrap(),
		[(generation, ChatUserAction::Seen { message_id: "middle".into() })]
	);
	let unread: Vec<bool> =
		screen.last().unwrap().messages.iter().map(|entry| entry.unread).collect();
	assert_eq!(unread, [false, false, true]);
	assert!(messages(&store, &ctx, ROOM).is_empty(), "neither page went to SQL");
}

/// A Worker that takes every action and gives an empty page.
#[derive(Default)]
struct AnsweringWorker {
	sent: Mutex<Vec<ProductChatUserActionRequest>>,
	pages: Mutex<Vec<ProductChatMessagesQueryRequest>>,
	pending_action: Mutex<Option<oneshot::Receiver<ProductRoomActionAnswer>>>,
	pending_page: Mutex<Option<oneshot::Receiver<ProductRoomPageAnswer>>>,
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

fn room_services() -> Arc<RuntimeServices> {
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

#[test]
fn switching_sources_releases_the_worker_and_keeps_only_host_messages_in_sql() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	assert!(actions.install(store.clone(), signed_in()), "the runtime owns the chat store");
	let workers = services.workers();
	let screen = Arc::new(Screen::default());
	let first = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	assert_eq!(workers.state(&ctx.product_id), WorkerState::Pending);
	let worker = Arc::new(AnsweringWorker::default());
	actions.link(&ctx.product_id, 8, worker.clone());
	actions.product_rooms_ready(&ctx.product_id, [8]);
	wait_until(|| screen.ready(), "the Worker answers the first page without registration");
	assert_eq!(workers.state(&ctx.product_id), WorkerState::Pending);
	update(&store, &ctx, ROOM, ChatFeedUpdate::New(contact("live"))).unwrap();
	wait_until(|| screen.ids() == ["live"], "the feed reaches the open window");
	assert_eq!(
		finish(first.send_text("reply".into(), Some("live".into()))),
		NativeProductRoomActionOutcome::Done
	);
	assert!(
		matches!(
			worker.sent.lock().unwrap().as_slice(),
			[ProductChatUserActionRequest {
				action: ChatUserAction::NewMessage {
					body: ChatMessageBody::Text { text }, reply_to: Some(quote),
					message_id: Some(id), timestamp: Some(_),
				}, ..
			}] if text == "reply" && quote == "live" && !id.is_empty()
		),
		"the product receives the quote and the host's stable id and timestamp"
	);
	assert!(messages(&store, &ctx, ROOM).is_empty(), "product messages never went to SQL");

	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	wait_until(|| screen.closed.load(Ordering::SeqCst), "the product screen closes on the move");
	assert_eq!(workers.state(&ctx.product_id), WorkerState::Idle);
	assert_eq!(
		finish(first.send_text("stale".into(), None)),
		NativeProductRoomActionOutcome::Refused { reason: None }
	);
	let send = |id: &str| {
		finish(store.append_user_message(
			&ctx.product_id,
			ROOM,
			Some(id.into()),
			ChatMessageBody::Text { text: id.into() },
			None,
			Some(1),
		))
		.unwrap()
		.route
	};
	assert_eq!(send("local"), NativeChatSendRoute::MessagePosted);
	finish(actions.register(&ctx.product_id, 8, ROOM)).unwrap();
	assert_eq!(send("registered"), NativeChatSendRoute::UserAction);
	wait_until(
		|| worker.sent.lock().unwrap().len() == 2,
		"only the registered host send reaches the Worker",
	);
	assert_eq!(messages(&store, &ctx, ROOM).len(), 2);

	create_room(&store, &ctx, ROOM, PRODUCT_SOURCE).unwrap();
	assert_eq!(room(&store, &ctx, ROOM).unwrap().config_generation, generation + 2);
	assert!(messages(&store, &ctx, ROOM).is_empty(), "the move discarded the host history");
	let reopened = Arc::new(Screen::default());
	let second = finish(open_product_room(&store, key(&ctx), reopened.clone())).unwrap();
	wait_until(|| reopened.ready(), "the Worker answers for the product again");
	assert!(reopened.ids().is_empty(), "the first window's live message did not return");
	second.close_room();
	wait_until(
		|| workers.state(&ctx.product_id) == WorkerState::Idle,
		"closing releases the Worker",
	);
}

fn wait_for_page_and_action(services: &RuntimeServices, ctx: &ProductContext) {
	test_support::wait_until(
		|| services.workers().count(&ctx.product_id) == 3,
		"the open screen, page and action each hold the product's Worker",
	);
}

#[test]
fn a_worker_that_starts_after_a_source_switch_gets_no_old_page_or_action() {
	use futures::FutureExt;

	let (_dir, store, ctx, _) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	assert!(actions.install(store.clone(), signed_in()), "the runtime owns the chat store");
	let screen = Arc::new(Screen::default());
	let room = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	let sender = room.clone();
	let (task, send) = async move { sender.send_text("stale".into(), None).await }.remote_handle();
	Spawner::for_test().spawn(task);
	wait_for_page_and_action(&services, &ctx);
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	wait_until(|| screen.closed.load(Ordering::SeqCst), "the source switch closed the window");
	create_room(&store, &ctx, ROOM, PRODUCT_SOURCE).unwrap();
	let worker = Arc::new(AnsweringWorker::default());
	actions.link(&ctx.product_id, 8, worker.clone());
	actions.product_rooms_ready(&ctx.product_id, [8]);
	assert_eq!(finish(send), NativeProductRoomActionOutcome::Refused { reason: None });
	wait_until(
		|| services.workers().state(&ctx.product_id) == WorkerState::Idle,
		"the page and action both released the Worker",
	);
	assert!(worker.sent.lock().unwrap().is_empty(), "the action belonged to another generation");
	assert!(worker.pages.lock().unwrap().is_empty(), "the old screen must not ask the new Worker");
}

// The host asks who reacted only in a room that declares `reactionDetails`,
// and shows only an answer that passes the screen of a feed reaction.
#[test]
fn the_host_asks_who_reacted_only_where_the_room_declares_it() {
	let (_dir, store, ctx, _) = kept_room();
	let detailed = ChatRoomConfig { product_source: true, reaction_details: true };
	assert_eq!(
		create_room(&store, &ctx, "detailed", detailed.clone()),
		Err(HostChatCreateRoomError::UnsupportedConfig)
	);
	let store = store.with_reaction_details();
	create_room(&store, &ctx, "detailed", detailed).unwrap();
	let hosted = ChatRoomConfig { product_source: false, reaction_details: true };
	create_room(&store, &ctx, "stored", hosted).unwrap();
	create_room(&store, &ctx, "plain", ChatRoomConfig::default()).unwrap();
	let store = Arc::new(store);
	let actions = Arc::new(ChatUserActions::new(
		Weak::new(),
		Spawner::for_test(),
		Arc::new(ManualTimer::default()),
	));
	assert!(actions.install(store.clone(), signed_in()));
	actions.link(&ctx.product_id, 8, Arc::new(AnsweringWorker::default()));
	actions.product_rooms_ready(&ctx.product_id, [8]);
	let link = store.product_rooms().link().expect("the runtime installed its route");
	let ask = |room_id: &str, message_id: &str| {
		block_on(link.reactions(
			&ctx.product_id,
			ProductChatReactionsQueryRequest {
				room_id: room_id.into(),
				message_id: message_id.into(),
			},
		))
	};

	for room in [ROOM, "plain"] {
		assert_eq!(ask(room, "m1"), Err(CallError::Domain(ProductChatQueryError::NotAvailable)));
	}
	for room in ["detailed", "stored"] {
		assert_eq!(ask(room, "m1").map(|answer| answer.reactions.len()), Ok(1));
		assert!(matches!(ask(room, "forged"), Err(CallError::MalformedFrame { .. })));
	}
}

#[test]
fn reaction_details_belong_to_the_viewing_session_in_both_storage_modes() {
	use crate::host_logic::session::SessionState;

	let (_dir, store, ctx, _) = kept_room();
	let store = Arc::new(store.with_reaction_details());
	for (room, product_source) in [("stored", false), ("kept", true)] {
		let config = ChatRoomConfig { product_source, reaction_details: true };
		create_room(&store, &ctx, room, config).unwrap();
	}
	let services = room_services();
	let actions = services.chat_user_actions();
	let session = SessionState::new();
	assert!(actions.install(store, session.clone()), "the runtime installs its route");
	let worker = actions.worker_store().unwrap();
	let binding = worker.bind_outbox(session.clone(), &Spawner::for_test());
	actions.link(&ctx.product_id, 8, Arc::new(AnsweringWorker::default()));
	actions.product_rooms_ready(&ctx.product_id, [8]);
	let query = |room: &str| {
		worker.query_reactions(
			&ctx.product_id,
			ProductChatReactionsQueryRequest { room_id: room.into(), message_id: "m1".into() },
		)
	};
	for room in ["stored", "kept"] {
		assert_eq!(finish(query(room)), NativeProductRoomReactions::NotAvailable);
		session.set_session(outbox_session([7; 32]));
		assert_eq!(
			finish(query(room)),
			NativeProductRoomReactions::Reactions {
				reactions: vec![ChatReactionDetail {
					participant_id: "contact".into(),
					emoji: "👍".into(),
					timestamp: 1,
				}],
			}
		);
		let earlier = query(room);
		let config = ChatRoomConfig { product_source: room == "kept", reaction_details: true };
		create_room(&worker, &ctx, room, config).unwrap();
		assert_eq!(finish(earlier), NativeProductRoomReactions::NotAvailable);
		let earlier = query(room);
		session.clear_session();
		session.set_session(outbox_session([7; 32]));
		assert_eq!(finish(earlier), NativeProductRoomReactions::NotAvailable);
		session.clear_session();
	}
	session.set_session(outbox_session([7; 32]));
	let earlier = query("stored");
	drop(binding);
	let _replacement = worker.bind_outbox(session.clone(), &Spawner::for_test());
	assert_eq!(finish(earlier), NativeProductRoomReactions::NotAvailable);
	let earlier = query("stored");
	assert_eq!(finish(worker.delete_room(&ctx.product_id, "stored")), Ok(true));
	let config = ChatRoomConfig { product_source: false, reaction_details: true };
	create_room(&worker, &ctx, "stored", config).unwrap();
	assert_eq!(finish(earlier), NativeProductRoomReactions::NotAvailable);
	assert!(
		matches!(finish(query("stored")), NativeProductRoomReactions::Reactions { .. }),
		"the replacement room can still query its own reactions"
	);
	let earlier = query("stored");
	actions.release();
	assert_eq!(finish(earlier), NativeProductRoomReactions::NotAvailable);
}

// One route per action: an action reaches the product only in a room that
// keeps its messages there, under the configuration the user acted in, and a
// room the host stores never takes this route. Declaring the room with
// `productSource` already says the product answers its actions, as in v0.2, so
// they need no registration: the Worker that registered the room takes them,
// else the product's latest Worker, the same as its pages.
#[test]
fn the_product_hears_the_actions_of_a_room_it_keeps_without_registering_it() {
	let (_dir, store, ctx, generation) = kept_room();
	create_room(&store, &ctx, "stored", ChatRoomConfig::default()).unwrap();
	let store = Arc::new(store);
	let timer = Arc::new(ManualTimer::default());
	let actions = Arc::new(ChatUserActions::new(Weak::new(), Spawner::for_test(), timer.clone()));
	assert!(actions.install(store.clone(), signed_in()));
	let link = store.product_rooms().link().expect("the runtime installed its route");
	let act = |room_id: &str, generation| {
		link.user_action(
			&ctx.product_id,
			generation,
			ProductChatUserActionRequest {
				room_id: room_id.into(),
				action: ChatUserAction::Seen { message_id: "m1".into() },
			},
		)
	};
	let ask = |room_id: &str, page_size| {
		finish(link.messages_page(
			&ctx.product_id,
			ProductChatMessagesQueryRequest {
				room_id: room_id.into(),
				anchor: ChatPageAnchor::Before { cursor: None },
				page_size,
			},
		))
	};
	let not_available = Err(CallError::Domain(ProductChatUserActionError::NotAvailable));
	let acknowledged = Ok(ProductChatUserActionResponse::Acknowledged);

	let abandoned = Arc::new(AnsweringWorker::default());
	actions.link(&ctx.product_id, 7, abandoned.clone());
	actions.unlink(&ctx.product_id, 7);
	actions.product_rooms_ready(&ctx.product_id, [7]);
	let registering = Arc::new(AnsweringWorker::default());
	actions.link(&ctx.product_id, 8, registering.clone());
	let started = timer.sleeps();
	let unserved = act(ROOM, generation);
	wait_until(|| timer.sleeps() > started, "the action waits for a Worker of its product");
	timer.advance(core::time::Duration::from_secs(30));
	assert_eq!(finish(unserved), Err(CallError::Unsupported));
	assert!(abandoned.sent.lock().unwrap().is_empty(), "a late handshake cannot resurrect a link");
	assert!(registering.sent.lock().unwrap().is_empty(), "a socket alone is not a ready Worker");

	actions.product_rooms_ready(&ctx.product_id, [8]);
	let latest = Arc::new(AnsweringWorker::default());
	actions.link(&ctx.product_id, 9, latest.clone());
	assert_eq!(ask(ROOM, 10), page(Vec::new()));
	assert_eq!(
		registering.pages.lock().unwrap().len(),
		1,
		"a reconnect cannot displace a ready link"
	);
	actions.product_rooms_ready(&ctx.product_id, [8, 9]);

	assert_eq!(ask("stored", 10), Err(CallError::Domain(ProductChatQueryError::NotAvailable)));
	assert!(matches!(ask(ROOM, 0), Err(CallError::MalformedFrame { .. })));
	assert_eq!(ask(ROOM, 10), page(Vec::new()), "the latest Worker answers a page");
	assert_eq!(latest.pages.lock().unwrap().len(), 1);

	assert_eq!(finish(act("stored", 0)), not_available);
	assert_eq!(finish(act(ROOM, generation + 1)), not_available);
	assert_eq!(finish(act(ROOM, generation)), acknowledged, "no registration needed");
	assert_eq!(block_on(actions.register(&ctx.product_id, 8, ROOM)), Ok(()));
	assert_eq!(finish(act(ROOM, generation)), acknowledged);
	assert_eq!(
		(registering.sent.lock().unwrap().len(), latest.sent.lock().unwrap().len()),
		(1, 1),
		"the latest Worker took the first action, the registering one the second"
	);
}
