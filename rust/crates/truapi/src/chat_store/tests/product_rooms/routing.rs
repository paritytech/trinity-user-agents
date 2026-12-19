//! Worker routing and changes of source.

use super::{
	AnsweringWorker, Arc, CallError, ChatFeedUpdate, ChatMessageBody, ChatPageAnchor,
	ChatReactionDetail, ChatRoomConfig, ChatUserAction, ChatUserActions, HostChatCreateRoomError,
	ManualTimer, NativeChatSendRoute, NativeProductRoomActionOutcome, NativeProductRoomReactions,
	Ordering, PRODUCT_SOURCE, ProductChatMessagesQueryRequest, ProductChatQueryError,
	ProductChatReactionsQueryRequest, ProductChatUserActionError, ProductChatUserActionRequest,
	ProductChatUserActionResponse, ProductRoomEvent, ROOM, Screen, ScriptedProduct, Spawner, Weak,
	WorkerState, block_on, contact, create_room, finish, kept_room, key, messages, open,
	open_product_room, outbox_session, page, room, room_services, signed_in, test_support, update,
	wait_for_page_and_action, wait_until,
};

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
	finish(actions.register(
		&ctx.product_id,
		8,
		ROOM,
		actions.registration_scope(&ctx.product_id, ROOM),
	))
	.unwrap();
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

// Product, host and product storage can all commit before an open screen reads
// the first change. The move to the host still closes the screen, as it would
// if the screen had read it at once.
#[test]
fn a_quick_return_to_product_storage_still_closes_the_screen() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().push(page(vec![contact("m1")]));
	let (room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ready(), "the newest page shows");
	let mut events = store.product_rooms().open(key(&ctx), Arc::default());

	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	create_room(&store, &ctx, ROOM, PRODUCT_SOURCE).unwrap();

	assert_eq!(test_support::next(&mut events), Some(ProductRoomEvent::HostStored));
	assert_eq!(test_support::next(&mut events), Some(ProductRoomEvent::Reset));
	wait_until(|| screen.closed.load(Ordering::SeqCst), "the first screen closes");
	assert_eq!(
		finish(room.send_text("stale".into(), None)),
		NativeProductRoomActionOutcome::Refused { reason: None }
	);
	assert_eq!(product.asked.lock().unwrap().len(), 1, "the closed screen asks no new page");
}

// A declaration that keeps product storage starts the screen again. A move to
// the host closes it, whatever source the room has when the screen reads it,
// and a reset sent before the move does not start the screen again first.
#[test]
fn a_screen_restarts_on_product_storage_and_closes_on_a_move_to_the_host() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product
		.pages
		.lock()
		.unwrap()
		.extend([page(vec![contact("m1")]), page(vec![contact("m2")])]);
	let (room, screen) = open(&store, &ctx, &product);
	wait_until(|| screen.ready() && screen.ids() == ["m1"], "the newest page shows");

	create_room(&store, &ctx, ROOM, PRODUCT_SOURCE).unwrap();
	wait_until(|| screen.ready() && screen.ids() == ["m2"], "the screen starts again");
	assert!(!screen.closed.load(Ordering::SeqCst));

	// Declarations send their events under the write order, as here.
	let hub = store.product_rooms();
	let room_key = key(&ctx);
	let order = block_on(store.user_action_order.lock());
	hub.reset(&room_key);
	ProductRoomEvent::HostStored.end_declaration(&hub, &room_key);
	hub.reset(&room_key);
	drop(order);
	wait_until(|| screen.closed.load(Ordering::SeqCst), "the move to the host closes the screen");
	assert_eq!(product.asked.lock().unwrap().len(), 2, "the screen did not start again");
	assert!(!room.owner_changed(), "a change of source is not a new owner");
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
	assert_eq!(
		block_on(actions.register(
			&ctx.product_id,
			8,
			ROOM,
			actions.registration_scope(&ctx.product_id, ROOM)
		)),
		Ok(())
	);
	assert_eq!(finish(act(ROOM, generation)), acknowledged);
	assert_eq!(
		(registering.sent.lock().unwrap().len(), latest.sent.lock().unwrap().len()),
		(1, 1),
		"the latest Worker took the first action, the registering one the second"
	);
}
