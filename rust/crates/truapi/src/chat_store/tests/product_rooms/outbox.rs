//! An open product window and the sender share one entry, never a second history.

use super::*;
use crate::host_logic::session::SessionState;

const ACCOUNT: [u8; 32] = [7; 32];

fn login_session() -> Arc<SessionState> {
	let session = SessionState::new();
	session.set_session(outbox_session(ACCOUNT));
	session
}

#[test]
fn a_product_window_and_its_cache_keep_an_unanswered_edit_private_until_acceptance() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	let login = login_session();
	assert!(actions.install(store.clone(), login.clone()), "the runtime owns the store");
	let _binding = actions.bind_outbox(&store);
	let worker = Arc::new(AnsweringWorker::default());
	let (answer, pending) = oneshot::channel();
	*worker.pending_action.lock().unwrap() = Some(pending);
	actions.link(&ctx.product_id, 8, worker.clone());
	actions.product_rooms_ready(&ctx.product_id, [8]);
	let screen = Arc::new(Screen::default());
	let room = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	wait_until(|| screen.ready(), "the first page arrived");
	update(&store, &ctx, ROOM, ChatFeedUpdate::New(message("mine", "user", "original"))).unwrap();
	wait_until(|| screen.ids() == ["mine"], "the original is visible");
	let editing = room.clone();
	let (done, outcome) = oneshot::channel();
	let edit = Spawner::for_test().spawn_observation(async move {
		let _ = done.send(editing.edit("mine".into(), "draft".into()).await);
	});
	let edited = || {
		screen.last().is_some_and(|window| {
			window
				.messages
				.iter()
				.any(|shown| shown.message.body == (ChatMessageBody::Text { text: "draft".into() }))
		})
	};
	wait_until(
		|| worker.sent.lock().unwrap().len() == 1 && edited(),
		"the writer sees the pending edit",
	);
	assert_eq!(
		store.product_rooms().kept(&key(&ctx), generation).unwrap().messages,
		[message("mine", "user", "original")],
		"the cache keeps only the committed copy"
	);
	login.clear_session();
	login.set_session(outbox_session(ACCOUNT));
	wait_until(|| screen.closed.load(Ordering::SeqCst), "the original window closed");
	assert!(room.owner_changed(), "the same account cannot reuse its old window");
	assert_eq!(
		finish(room.send_text("stale".into(), None)),
		NativeProductRoomActionOutcome::Refused { reason: None }
	);
	answer.send(Ok(ProductChatUserActionResponse::Acknowledged)).unwrap();
	assert_eq!(finish(outcome).unwrap(), NativeProductRoomActionOutcome::Done);
	assert!(screen.ids().is_empty(), "the accepted edit cannot reopen the old window");
	assert_eq!(store.product_rooms().kept(&key(&ctx), generation), None);
	assert!(finish(store.outbox_rooms(&ACCOUNT)).unwrap().is_empty(), "no stale input queued");
	drop(edit);
}

#[test]
fn a_disconnected_worker_waiting_for_registration_cannot_displace_the_live_one() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	assert!(actions.install(store.clone(), login_session()), "the runtime owns the store");
	let live = Arc::new(AnsweringWorker::default());
	actions.link(&ctx.product_id, 1, live.clone());
	finish(actions.register(
		&ctx.product_id,
		1,
		ROOM,
		actions.registration_scope(&ctx.product_id, ROOM),
	))
	.unwrap();
	actions.link(&ctx.product_id, 2, Arc::new(AnsweringWorker::default()));
	actions.product_rooms_ready(&ctx.product_id, [1, 2]);
	finish(async {
		let order = store.user_action_order.lock().await;
		let mut registration = core::pin::pin!(actions.register(
			&ctx.product_id,
			2,
			ROOM,
			actions.registration_scope(&ctx.product_id, ROOM)
		));
		assert!(futures::poll!(&mut registration).is_pending(), "dispatch owns the turn");
		actions.unlink(&ctx.product_id, 2);
		drop(order);
		assert_eq!(registration.await, Err(CallError::Unsupported));
	});
	let fallback = Arc::new(AnsweringWorker::default());
	actions.link(&ctx.product_id, 3, fallback.clone());
	actions.product_rooms_ready(&ctx.product_id, [3]);
	let link = store.product_rooms().link().unwrap();
	let request = ProductChatUserActionRequest {
		room_id: ROOM.into(),
		action: ChatUserAction::Seen { message_id: "seen".into() },
	};
	finish(link.user_action(&ctx.product_id, generation, request.clone())).unwrap();
	assert_eq!(*live.sent.lock().unwrap(), [request]);
	assert!(fallback.sent.lock().unwrap().is_empty(), "the original registration survived");
}

#[test]
fn a_screen_closed_while_its_send_waits_for_the_store_cannot_enqueue() {
	let (_dir, store, ctx, _) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	assert!(actions.install(store.clone(), login_session()), "this runtime owns the store");
	let _binding = actions.bind_outbox(&store);
	let screen = Arc::new(Screen::default());
	let room = finish(open_product_room(&store, key(&ctx), screen)).unwrap();
	finish(async {
		let order = store.user_action_order.lock().await;
		let mut send = core::pin::pin!(room.send_text("draft".into(), None));
		assert!(futures::poll!(&mut send).is_pending(), "the write waits behind dispatch");
		room.close_room();
		drop(order);
		assert_eq!(send.await, NativeProductRoomActionOutcome::Refused { reason: None });
	});
	assert!(finish(store.outbox_rooms(&ACCOUNT)).unwrap().is_empty(), "no stale send queued");
}

#[test]
fn a_feed_waiting_for_the_dispatch_guard_cannot_reach_a_later_login() {
	let (_dir, store, ctx, _) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	let login = login_session();
	assert!(actions.install(store.clone(), login.clone()), "the runtime owns the store");
	let _binding = actions.bind_outbox(&store);
	finish(async {
		let guard = store.user_action_order.lock().await;
		let mut write = core::pin::pin!(store.update_feed_atomic(
			&ctx,
			HostChatUpdateFeedRequest {
				room_id: ROOM.into(),
				update: new_message("old", "contact", "old session"),
			},
		));
		assert!(futures::poll!(&mut write).is_pending(), "the feed waits behind dispatch");
		login.clear_session();
		login.set_session(outbox_session(ACCOUNT));
		let mut events = store.product_rooms().open(key(&ctx), Arc::default());
		drop(guard);
		assert_eq!(
			write.await,
			Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownRoom })
		);
		assert!(events.try_recv().is_err(), "the fresh login must not receive the old feed");
	});
}

#[test]
fn a_product_change_waiting_behind_another_answer_expires_with_its_session() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	let login = login_session();
	assert!(actions.install(store.clone(), login.clone()), "this runtime owns the store");
	let _binding = actions.bind_outbox(&store);
	let worker = Arc::new(AnsweringWorker::default());
	let (answer, pending) = oneshot::channel();
	*worker.pending_action.lock().unwrap() = Some(pending);
	actions.link(&ctx.product_id, 8, worker.clone());
	actions.product_rooms_ready(&ctx.product_id, [8]);
	let link = store.product_rooms().link().unwrap();
	let seen = |id: &str| {
		link.user_action(
			&ctx.product_id,
			generation,
			ProductChatUserActionRequest {
				room_id: ROOM.into(),
				action: ChatUserAction::Seen { message_id: id.into() },
			},
		)
	};
	let first = seen("first");
	wait_until(|| worker.sent.lock().unwrap().len() == 1, "the first action is in flight");
	let second = seen("second");
	login.set_session(outbox_session([9; 32]));
	answer.send(Ok(ProductChatUserActionResponse::Acknowledged)).unwrap();
	assert_eq!(finish(first), Ok(ProductChatUserActionResponse::Acknowledged));
	assert_eq!(finish(second), Err(CallError::Unsupported));
	assert_eq!(worker.sent.lock().unwrap().len(), 1);
}

#[test]
fn a_fresh_login_of_the_same_account_sees_the_committed_send_without_replay() {
	let (_dir, store, ctx, _) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	let login = login_session();
	assert!(actions.install(store.clone(), login.clone()), "this runtime owns the store");
	let _binding = actions.bind_outbox(&store);
	let worker = Arc::new(AnsweringWorker::default());
	let (accept, pending) = oneshot::channel();
	*worker.pending_action.lock().unwrap() = Some(pending);
	actions.link(&ctx.product_id, 8, worker.clone());
	actions.product_rooms_ready(&ctx.product_id, [8]);
	let first = Arc::new(Screen::default());
	let room = finish(open_product_room(&store, key(&ctx), first.clone())).unwrap();
	assert_eq!(finish(room.send_text("mine".into(), None)), NativeProductRoomActionOutcome::Done);
	wait_until(|| !worker.sent.lock().unwrap().is_empty(), "the send reached the Worker");
	login.clear_session();
	login.set_session(outbox_session(ACCOUNT));
	wait_until(|| first.closed.load(Ordering::SeqCst), "the old screen closed");
	let fresh = Arc::new(Screen::default());
	let _room = finish(open_product_room(&store, key(&ctx), fresh.clone())).unwrap();
	wait_until(|| fresh.ready() && !fresh.ids().is_empty(), "the new screen shows the send");
	let id = fresh.ids().remove(0);
	let created = message(&id, "user", "mine");
	accept.send(Ok(ProductChatUserActionResponse::MessageCreated(created))).unwrap();
	let confirmed = [(id, ChatMessageStatus::Sent, None)];
	wait_until(|| shown_outbox(&fresh) == confirmed, "the accepted message stays visible");
	assert!(first.ids().is_empty(), "the earlier screen stays closed");
	assert_eq!(worker.sent.lock().unwrap().len(), 1);
}

#[test]
fn a_page_started_before_outbox_settlement_cannot_erase_the_confirmed_send() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	assert!(actions.install(store.clone(), login_session()), "this runtime owns the store");
	let _binding = actions.bind_outbox(&store);
	let worker = Arc::new(AnsweringWorker::default());
	let (give_page, pending_page) = oneshot::channel();
	let (accept, pending_action) = oneshot::channel();
	*worker.pending_page.lock().unwrap() = Some(pending_page);
	*worker.pending_action.lock().unwrap() = Some(pending_action);
	actions.link(&ctx.product_id, 8, worker.clone());
	actions.product_rooms_ready(&ctx.product_id, [8]);
	let screen = Arc::new(Screen::default());
	let room = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	wait_until(|| !worker.pages.lock().unwrap().is_empty(), "the Worker holds the old page");
	assert_eq!(finish(room.send_text("mine".into(), None)), NativeProductRoomActionOutcome::Done);
	wait_until(|| !worker.sent.lock().unwrap().is_empty(), "the Worker received the pending send");
	let action = worker.sent.lock().unwrap()[0].action.clone();
	let ChatUserAction::NewMessage { message_id: Some(id), timestamp: Some(timestamp), .. } =
		action
	else {
		panic!("the outbox supplied the id and timestamp")
	};
	let pending = [(id.clone(), ChatMessageStatus::Preparing, Some(ChatOutboxStatus::Sending))];
	wait_until(|| shown_outbox(&screen) == pending, "the outbox shows the pending send");
	let created = ChatMessage { timestamp, ..message(&id, "user", "mine") };
	accept
		.send(Ok(ProductChatUserActionResponse::MessageCreated(created.clone())))
		.unwrap();
	let confirmed = [(id, ChatMessageStatus::Sent, None)];
	wait_until(|| shown_outbox(&screen) == confirmed, "the accepted copy replaced the overlay");
	assert!(finish(store.outbox_rooms(&ACCOUNT)).unwrap().is_empty(), "the send is settled");
	give_page.send(page(Vec::new())).unwrap();
	wait_until(|| screen.ready(), "the older page finished");
	assert_eq!(shown_outbox(&screen), confirmed);
	assert_eq!(store.product_rooms().kept(&key(&ctx), generation).unwrap().messages, [created]);
}

#[test]
fn pending_text_and_changes_go_in_order_without_registering_the_product_room() {
	let (_dir, store, ctx, _) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	assert!(actions.install(store.clone(), login_session()), "this runtime owns the store");
	let _binding = actions.bind_outbox(&store);
	let screen = Arc::new(Screen::default());
	let worker = Arc::new(AnsweringWorker::default());
	let (answer, pending) = oneshot::channel();
	*worker.pending_action.lock().unwrap() = Some(pending);
	actions.link(&ctx.product_id, 8, worker.clone());
	let room = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	assert_eq!(finish(room.send_text("first".into(), None)), NativeProductRoomActionOutcome::Done);
	wait_until(|| !screen.ids().is_empty(), "the unready Worker cannot delay local display");
	let id = screen.ids().remove(0);
	assert_eq!(
		shown_outbox(&screen),
		[(id.clone(), ChatMessageStatus::Preparing, Some(ChatOutboxStatus::Sending))]
	);
	assert!(worker.sent.lock().unwrap().is_empty(), "a link alone is not a ready Worker");
	actions.product_rooms_ready(&ctx.product_id, [8]);
	wait_until(
		|| screen.ready() && worker.sent.lock().unwrap().len() == 1,
		"the Worker gets the send without registration",
	);
	assert_eq!(
		finish(room.edit(id.clone(), "second".into())),
		NativeProductRoomActionOutcome::Done
	);
	assert_eq!(
		finish(room.toggle_reaction(id.clone(), "👍".into())),
		NativeProductRoomActionOutcome::Done
	);
	let created = message(&id, "user", "first");
	answer.send(Ok(ProductChatUserActionResponse::MessageCreated(created))).unwrap();
	wait_until(
		|| finish(store.outbox_rooms(&ACCOUNT)).unwrap().is_empty(),
		"all three actions settled",
	);
	wait_until(
		|| {
			screen.last().is_some_and(|window| matches!(window.messages.as_slice(), [shown] if shown.outbox.is_none() && shown.message.body == (ChatMessageBody::Text { text: "second".into() }) && shown.message.reactions.len() == 1))
		},
		"the product copy shows the accepted changes",
	);
	let sent: Vec<_> = worker
		.sent
		.lock()
		.unwrap()
		.iter()
		.map(|request| request.action.clone())
		.collect();
	assert!(
		matches!(sent.as_slice(), [ChatUserAction::NewMessage { message_id: Some(first), .. }, ChatUserAction::EditMessage { message_id: second, .. }, ChatUserAction::ReactionPlaced { message_id: third, .. }] if first == &id && second == &id && third == &id),
		"a single id ties the changes to the send"
	);
	assert_eq!(screen.ids(), [id]);
	assert!(messages(&store, &ctx, ROOM).is_empty(), "the product owns the history");
}

#[test]
fn an_answer_after_a_real_source_change_cannot_move_the_send_to_the_new_route() {
	let (_dir, store, ctx, _) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	assert!(actions.install(store.clone(), login_session()), "this runtime owns the store");
	let _binding = actions.bind_outbox(&store);
	let screen = Arc::new(Screen::default());
	let worker = Arc::new(AnsweringWorker::default());
	let (answer, pending) = oneshot::channel();
	*worker.pending_action.lock().unwrap() = Some(pending);
	actions.link(&ctx.product_id, 8, worker.clone());
	actions.product_rooms_ready(&ctx.product_id, [8]);
	let room = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	wait_until(|| screen.ready(), "the screen has opened");
	assert_eq!(
		finish(room.send_text("draft".into(), Some("deleted".into()))),
		NativeProductRoomActionOutcome::QuoteUnavailable
	);
	assert!(
		finish(store.outbox_rooms(&ACCOUNT)).unwrap().is_empty(),
		"a missing quote keeps the draft out of the queue"
	);
	assert_eq!(finish(room.send_text("draft".into(), None)), NativeProductRoomActionOutcome::Done);
	wait_until(
		|| worker.sent.lock().unwrap().len() == 1 && !screen.ids().is_empty(),
		"the send is in flight",
	);
	let id = screen.ids().remove(0);
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	wait_until(|| screen.closed.load(Ordering::SeqCst), "the old window closes");
	finish(actions.register(
		&ctx.product_id,
		8,
		ROOM,
		actions.registration_scope(&ctx.product_id, ROOM),
	))
	.unwrap();
	let _ = answer.send(Ok(ProductChatUserActionResponse::Acknowledged));
	wait_until(|| !messages(&store, &ctx, ROOM).is_empty(), "the host shows the stale text");
	let stored = messages(&store, &ctx, ROOM).remove(0);
	assert_eq!(
		(stored.message_id, stored.status, stored.outbox),
		(
			id,
			ChatMessageStatus::Failed,
			Some(ChatOutboxStatus::Failed { failure: ChatOutboxFailure::Stale, retryable: false })
		)
	);
	assert_eq!(worker.sent.lock().unwrap().len(), 1);
}
