//! Product windows and unanswered calls belong to the runtime that opened them.

use std::sync::{Arc, Weak, atomic::Ordering};

use futures::channel::oneshot;
use truapi::{
	CallError,
	latest::{
		ChatFeedUpdate, ChatMessageBody, ChatMessageStatus, ChatPageAnchor, ChatRoomConfig,
		ChatUserAction, ProductChatMessagesQueryRequest, ProductChatReactionsQueryRequest,
		ProductChatUserActionRequest, ProductChatUserActionResponse,
	},
};

use super::{
	AnsweringWorker, PRODUCT_SOURCE, ROOM, Screen, contact, create_room, finish, kept_room, key,
	messages, open_product_room, room_services, signed_in, update, wait_until,
};
use crate::{
	Spawner, WorkerState,
	chat_store::{ChatStoreError, NativeChatSendRoute, NativeProductRoomActionOutcome},
	host_internal::chat_store::{ProductRequestOrigin, UserActionStore},
	runtime::ChatUserActions,
	time::ManualTimer,
};

#[test]
fn a_lazy_product_call_commits_under_the_declaration_but_waits_outside_it() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	let session = signed_in();
	assert!(actions.install(store.clone(), session.clone()), "the runtime owns the store");
	let origin = ProductRequestOrigin {
		owner: store.user_action_owner().unwrap(),
		product_id: ctx.product_id.clone(),
		room_id: ROOM.into(),
		session: session.lifetime().unwrap(),
		declaration: store.product_declaration(&ctx.product_id, ROOM),
	};
	let (reply, pending) = oneshot::channel::<()>();
	let (started, observed) = std::sync::mpsc::channel();
	let answer = finish(store.start_product_request(&origin, generation, |preferred| {
		let store = store.clone();
		Some(Box::pin(async move {
			started.send((preferred, store.user_action_order.try_lock().is_none())).unwrap();
			pending.await.unwrap();
		}))
	}))
	.expect("the room needs no registration");
	assert_eq!(observed.try_recv().unwrap(), (None, true));
	assert!(store.user_action_order.try_lock().is_some(), "waiting cannot block other writes");
	create_room(&store, &ctx, ROOM, PRODUCT_SOURCE).unwrap();
	let stale = finish(store.start_product_request::<()>(&origin, generation, |_| {
		panic!("the previous declaration must not reach a Worker")
	}));
	assert!(stale.is_none(), "an unchanged generation does not authorize the old call");
	reply.send(()).unwrap();
	finish(answer);
}

#[test]
fn repeated_product_declarations_end_waiting_calls_and_clear_the_worker_preference() {
	for delete in [false, true] {
		let (_dir, store, ctx, generation) = kept_room();
		let store = Arc::new(store);
		let timer = Arc::new(ManualTimer::default());
		let actions =
			Arc::new(ChatUserActions::new(Weak::new(), Spawner::for_test(), timer.clone()));
		assert!(actions.install(store.clone(), signed_in()), "the runtime owns the store");
		let old = Arc::new(AnsweringWorker::default());
		actions.link(&ctx.product_id, 1, old.clone());
		finish(actions.register(
			&ctx.product_id,
			1,
			ROOM,
			actions.registration_scope(&ctx.product_id, ROOM),
		))
		.unwrap();
		let link = store.product_rooms().link().unwrap();
		let page = || {
			link.messages_page(
				&ctx.product_id,
				ProductChatMessagesQueryRequest {
					room_id: ROOM.into(),
					anchor: ChatPageAnchor::Before { cursor: None },
					page_size: 1,
				},
			)
		};
		let send = || {
			link.user_action(
				&ctx.product_id,
				generation,
				ProductChatUserActionRequest {
					room_id: ROOM.into(),
					action: ChatUserAction::Seen { message_id: "current".into() },
				},
			)
		};
		let deferred = page();
		let waiting = send();
		wait_until(|| timer.sleeps() > 0, "the first call is waiting for a ready Worker");
		let queued = send();
		if delete {
			assert!(
				finish(store.delete_room(&ctx.product_id, ROOM)).unwrap(),
				"the old room existed"
			);
		}
		create_room(&store, &ctx, ROOM, PRODUCT_SOURCE).unwrap();
		assert_eq!(super::room(&store, &ctx, ROOM).unwrap().config_generation, generation);
		let latest = Arc::new(AnsweringWorker::default());
		actions.link(&ctx.product_id, 2, latest.clone());
		actions.product_rooms_ready(&ctx.product_id, [1, 2]);
		assert_eq!(finish(waiting), Err(CallError::Unsupported));
		assert_eq!(finish(queued), Err(CallError::Unsupported));
		assert_eq!(finish(deferred), Err(CallError::Unsupported));
		assert_eq!(finish(send()), Ok(ProductChatUserActionResponse::Acknowledged));
		assert_eq!(finish(page()), super::page(Vec::new()));
		assert_eq!((old.sent.lock().unwrap().len(), old.pages.lock().unwrap().len()), (0, 0));
		assert_eq!((latest.sent.lock().unwrap().len(), latest.pages.lock().unwrap().len()), (1, 1));
	}
}

#[test]
fn a_declaration_evicts_the_cache_before_a_delayed_screen_can_write_it_back() {
	let (_dir, store, ctx, generation) = kept_room();
	let hub = store.product_rooms();
	let pending = Arc::default();
	let _events = hub.open(key(&ctx), Arc::clone(&pending));
	let stale = super::WindowCacheEntry {
		messages: vec![contact("stale")],
		seen: None,
		reported_seen: None,
	};
	hub.keep(key(&ctx), generation, stale.clone(), &pending);
	create_room(&store, &ctx, ROOM, PRODUCT_SOURCE).unwrap();
	hub.keep(key(&ctx), generation, stale, &pending);
	assert_eq!(hub.kept(&key(&ctx), generation), None);
}

#[test]
fn the_next_login_does_not_prefer_the_previous_sessions_worker() {
	let (_dir, store, ctx, _) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	let session = signed_in();
	assert!(actions.install(store.clone(), session.clone()), "the runtime owns the store");
	let registered = Arc::new(AnsweringWorker::default());
	let latest = Arc::new(AnsweringWorker::default());
	actions.link(&ctx.product_id, 1, registered.clone());
	actions.link(&ctx.product_id, 2, latest.clone());
	actions.product_rooms_ready(&ctx.product_id, [1, 2]);
	finish(actions.register(
		&ctx.product_id,
		1,
		ROOM,
		actions.registration_scope(&ctx.product_id, ROOM),
	))
	.unwrap();
	let login = session.current().unwrap();
	session.clear_session();
	session.set_session(login);
	let screen = Arc::new(Screen::default());
	let _room = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	wait_until(|| screen.ready(), "the same account signed in again");
	assert!(registered.pages.lock().unwrap().is_empty(), "the old preference expired");
	assert_eq!(latest.pages.lock().unwrap().len(), 1);
}

#[test]
fn deleting_and_reusing_the_id_does_not_reopen_the_first_screen_or_take_its_page() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	assert!(actions.install(store.clone(), signed_in()), "the runtime owns the store");
	let worker = Arc::new(AnsweringWorker::default());
	let (reply, pending) = oneshot::channel();
	*worker.pending_page.lock().unwrap() = Some(pending);
	actions.link(&ctx.product_id, 1, worker.clone());
	actions.product_rooms_ready(&ctx.product_id, [1]);
	let screen = Arc::new(Screen::default());
	let old = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	wait_until(|| worker.pages.lock().unwrap().len() == 1, "the Worker owes a page");
	finish(store.delete_room(&ctx.product_id, ROOM)).unwrap();
	create_room(&store, &ctx, ROOM, PRODUCT_SOURCE).unwrap();
	let _ = reply.send(super::page(vec![contact("stale")]));
	wait_until(|| screen.closed.load(Ordering::SeqCst), "the deleted room closed");
	assert!(old.owner_changed(), "the old screen cannot follow a reused id");
	assert_eq!(
		finish(old.send_text("late".into(), None)),
		NativeProductRoomActionOutcome::Refused { reason: None }
	);
	assert!(screen.ids().is_empty(), "the deleted room's page was discarded");
	assert_eq!(store.product_rooms().kept(&key(&ctx), generation), None);
	assert_eq!(worker.pages.lock().unwrap().len(), 1);
}

#[test]
fn signing_out_ends_worker_waits_even_when_the_same_account_returns() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let services = super::room_services();
	let actions = services.chat_user_actions();
	let session = signed_in();
	assert!(actions.install(store.clone(), session.clone()), "the runtime owns the store");
	let screen = Arc::new(Screen::default());
	let room = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	let link = store.product_rooms().link().unwrap();
	let waiting = link.user_action(
		&ctx.product_id,
		generation,
		ProductChatUserActionRequest {
			room_id: ROOM.into(),
			action: ChatUserAction::Seen { message_id: "waiting".into() },
		},
	);
	super::wait_for_page_and_action(&services, &ctx);
	let original = session.current().unwrap();
	session.clear_session();
	assert!(store.product_rooms().link().is_none(), "there is no route while signed out");
	session.set_session(original);
	assert_eq!(finish(waiting), Err(CallError::Unsupported));
	wait_until(|| screen.closed.load(Ordering::SeqCst), "logout closes the loading window");
	assert!(room.owner_changed(), "the same key does not revive an old screen");
	let worker = Arc::new(AnsweringWorker::default());
	actions.link(&ctx.product_id, 8, worker.clone());
	actions.product_rooms_ready(&ctx.product_id, [8]);
	assert_eq!(
		finish(room.send_text("stale".into(), None)),
		NativeProductRoomActionOutcome::Refused { reason: None }
	);
	let fresh = Arc::new(Screen::default());
	let active = finish(open_product_room(&store, key(&ctx), fresh.clone())).unwrap();
	wait_until(|| fresh.ready(), "the next login opens its own window");
	assert_eq!(finish(active.send_text("new".into(), None)), NativeProductRoomActionOutcome::Done);
	assert_eq!(worker.sent.lock().unwrap().len(), 1);
	assert_eq!(worker.pages.lock().unwrap().len(), 1);
}

#[test]
fn a_session_switch_ends_pages_and_queued_actions_but_keeps_a_dispatched_answer() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	let session = signed_in();
	assert!(actions.install(store.clone(), session.clone()), "the runtime owns the store");
	let worker = Arc::new(AnsweringWorker::default());
	actions.link(&ctx.product_id, 8, worker.clone());
	actions.product_rooms_ready(&ctx.product_id, [8]);
	let screen = Arc::new(Screen::default());
	let room = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	wait_until(|| screen.ready(), "the first login opened a window");
	update(&store, &ctx, ROOM, ChatFeedUpdate::New(contact("private"))).unwrap();
	wait_until(|| screen.ids() == ["private"], "the first login has a cached page");
	let hub = store.product_rooms();
	let link = hub.link().unwrap();
	let (page_answer, pending) = oneshot::channel();
	*worker.pending_page.lock().unwrap() = Some(pending);
	room.reload();
	wait_until(|| worker.pages.lock().unwrap().len() == 2, "the reload reached the Worker");
	let request = worker.pages.lock().unwrap()[0].clone();
	let deferred = link.messages_page(&ctx.product_id, request);
	let (answer, pending) = oneshot::channel();
	*worker.pending_action.lock().unwrap() = Some(pending);
	let send = |id: &str| {
		link.user_action(
			&ctx.product_id,
			generation,
			ProductChatUserActionRequest {
				room_id: ROOM.into(),
				action: ChatUserAction::Seen { message_id: id.into() },
			},
		)
	};
	let sent = send("sent");
	wait_until(|| worker.sent.lock().unwrap().len() == 1, "the first action was dispatched");
	let queued = send("queued");
	let mut info = session.current().unwrap();
	info.lite_username = Some("updated".into());
	session.set_session(info.clone());
	assert!(Arc::ptr_eq(&store.product_rooms(), &hub), "a username change keeps the window");
	assert_eq!(hub.kept(&key(&ctx), generation).unwrap().messages, [contact("private")]);
	info.public_key = [42; 32];
	session.set_session(info);
	wait_until(|| screen.closed.load(Ordering::SeqCst), "switching accounts clears the screen");
	wait_until(|| page_answer.is_canceled(), "the pending page released the Worker");
	assert!(screen.ids().is_empty(), "the old messages are no longer visible");
	assert_eq!(hub.kept(&key(&ctx), generation), None);
	assert_eq!(store.product_rooms().kept(&key(&ctx), generation), None);
	assert_eq!(finish(deferred), Err(CallError::Unsupported));
	assert_eq!(
		finish(link.reactions(
			&ctx.product_id,
			ProductChatReactionsQueryRequest { room_id: ROOM.into(), message_id: "private".into() }
		)),
		Err(CallError::Unsupported)
	);
	answer.send(Ok(ProductChatUserActionResponse::Acknowledged)).unwrap();
	assert_eq!(finish(sent), Ok(ProductChatUserActionResponse::Acknowledged));
	assert_eq!(finish(queued), Err(CallError::Unsupported));
	assert_eq!(finish(send("late")), Err(CallError::Unsupported));
	assert_eq!(worker.sent.lock().unwrap().len(), 1);
	assert_eq!(worker.pages.lock().unwrap().len(), 2);
}

#[test]
fn takeover_closes_the_old_screen_and_isolates_the_new_cache_and_worker() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let first = room_services();
	let previous = first.chat_user_actions();
	assert!(previous.install(store.clone(), signed_in()), "the first runtime takes the store");
	let old_store = previous.worker_store().unwrap();
	let old_worker = Arc::new(AnsweringWorker::default());
	previous.link(&ctx.product_id, 8, old_worker.clone());
	previous.product_rooms_ready(&ctx.product_id, [8]);
	finish(previous.register(
		&ctx.product_id,
		8,
		ROOM,
		previous.registration_scope(&ctx.product_id, ROOM),
	))
	.unwrap();
	let old_hub = store.product_rooms();
	let old_link = old_hub.link().unwrap();
	let screen = Arc::new(Screen::default());
	let room = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	wait_until(|| screen.ready(), "the first Worker served a page");
	update(&old_store, &ctx, ROOM, ChatFeedUpdate::New(contact("private"))).unwrap();
	wait_until(|| screen.ids() == ["private"], "the old screen has a message to clear");
	assert!(old_hub.kept(&key(&ctx), generation).is_some(), "the old cache contains a page");

	let (answer, pending) = oneshot::channel();
	*old_worker.pending_action.lock().unwrap() = Some(pending);
	let send = |id: &str| {
		old_link.user_action(
			&ctx.product_id,
			generation,
			ProductChatUserActionRequest {
				room_id: ROOM.into(),
				action: ChatUserAction::Seen { message_id: id.into() },
			},
		)
	};
	let sent = send("sent");
	wait_until(|| old_worker.sent.lock().unwrap().len() == 1, "the first action was dispatched");
	let queued = send("queued");
	let next = room_services();
	let current = next.chat_user_actions();
	assert!(current.install(store.clone(), signed_in()), "the next runtime takes the same store");
	previous.release();
	assert_eq!(finish(sent), Err(CallError::Cancelled));
	assert!(answer.is_canceled(), "the old result cannot populate the new screen");
	assert_eq!(finish(queued), Err(CallError::Unsupported));
	assert_eq!(finish(send("late")), Err(CallError::Unsupported));
	assert_eq!(old_worker.sent.lock().unwrap().len(), 1);
	assert_eq!(
		finish(previous.register(
			&ctx.product_id,
			8,
			ROOM,
			previous.registration_scope(&ctx.product_id, ROOM)
		)),
		Err(CallError::Unsupported)
	);
	assert!(room.owner_changed(), "the old screen must not follow the new runtime");
	wait_until(|| screen.closed.load(Ordering::SeqCst), "the old screen closes");
	assert!(screen.ids().is_empty(), "the old messages are no longer displayed");
	assert_eq!(first.workers().state(&ctx.product_id), WorkerState::Idle);
	assert!(old_hub.link().is_none(), "the old hub no longer offers a route");
	assert!(
		old_store.product_rooms().link().is_none(),
		"a stale Worker cannot acquire a new route"
	);
	assert_eq!(store.product_rooms().kept(&key(&ctx), generation), None);
	assert!(
		matches!(
			finish(open_product_room(&old_store, key(&ctx), Arc::new(Screen::default()))),
			Err(ChatStoreError::NotConfigured)
		),
		"an old Worker cannot open the current owner's screen"
	);

	let worker = Arc::new(AnsweringWorker::default());
	current.link(&ctx.product_id, 9, worker.clone());
	current.product_rooms_ready(&ctx.product_id, [9]);
	let reopened = Arc::new(Screen::default());
	let active = finish(open_product_room(&store, key(&ctx), reopened.clone())).unwrap();
	wait_until(|| reopened.ready(), "the new Worker serves the product room without registration");
	assert!(update(&old_store, &ctx, ROOM, ChatFeedUpdate::New(contact("late"))).is_err());
	update(&store, &ctx, ROOM, ChatFeedUpdate::New(contact("current"))).unwrap();
	wait_until(|| reopened.ids() == ["current"], "only the new owner can update the feed");
	assert_eq!(finish(active.send_text("new".into(), None)), NativeProductRoomActionOutcome::Done);
	assert_eq!(worker.sent.lock().unwrap().len(), 1);
	current.release();
	wait_until(|| reopened.closed.load(Ordering::SeqCst), "shutdown closes the active screen");
	assert!(store.product_rooms().link().is_none(), "shutdown leaves no route");
}

#[test]
fn replacement_cancels_a_pending_page_and_refuses_queries_on_a_saved_route() {
	let (_dir, store, ctx, _) = kept_room();
	let store = Arc::new(store);
	let first = room_services();
	let previous = first.chat_user_actions();
	assert!(previous.install(store.clone(), signed_in()), "the first runtime takes the store");
	let worker = Arc::new(AnsweringWorker::default());
	let (answer, pending) = oneshot::channel();
	*worker.pending_page.lock().unwrap() = Some(pending);
	previous.link(&ctx.product_id, 8, worker.clone());
	previous.product_rooms_ready(&ctx.product_id, [8]);
	let old_link = store.product_rooms().link().unwrap();
	let screen = Arc::new(Screen::default());
	let _room = finish(open_product_room(&store, key(&ctx), screen.clone())).unwrap();
	wait_until(|| worker.pages.lock().unwrap().len() == 1, "the first page is in flight");
	let next = room_services();
	assert!(
		next.chat_user_actions().install(store.clone(), signed_in()),
		"the second runtime takes over"
	);
	wait_until(|| answer.is_canceled(), "the page no longer holds the Worker");
	wait_until(|| screen.closed.load(Ordering::SeqCst), "the loading screen closes");
	let request = worker.pages.lock().unwrap()[0].clone();
	assert_eq!(
		finish(old_link.messages_page(&ctx.product_id, request)),
		Err(CallError::Unsupported)
	);
	assert_eq!(worker.pages.lock().unwrap().len(), 1);
}

#[test]
fn a_host_registration_wait_does_not_delay_retirement_of_a_queued_product_action() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let timer = Arc::new(ManualTimer::default());
	let first = Arc::new(ChatUserActions::new(Weak::new(), Spawner::for_test(), timer.clone()));
	assert!(first.install(store.clone(), signed_in()), "the first runtime takes the store");
	create_room(&store, &ctx, "stored", ChatRoomConfig::default()).unwrap();
	first.link(&ctx.product_id, 1, Arc::new(AnsweringWorker::default()));
	finish(first.register(
		&ctx.product_id,
		1,
		"stored",
		first.registration_scope(&ctx.product_id, "stored"),
	))
	.unwrap();
	first.unlink(&ctx.product_id, 1);
	let stored = finish(store.append_user_message(
		&ctx.product_id,
		"stored",
		Some("waiting".into()),
		ChatMessageBody::Text { text: "waiting".into() },
		None,
		Some(1),
	))
	.unwrap();
	assert_eq!(stored.route, NativeChatSendRoute::UserAction);
	wait_until(|| timer.sleeps() > 0, "the host send awaits a registered Worker");
	let queued = store.product_rooms().link().unwrap().user_action(
		&ctx.product_id,
		generation,
		ProductChatUserActionRequest {
			room_id: ROOM.into(),
			action: ChatUserAction::Seen { message_id: "queued".into() },
		},
	);
	let next = room_services();
	assert!(
		next.chat_user_actions().install(store.clone(), signed_in()),
		"the second runtime takes over"
	);
	assert_eq!(finish(queued), Err(CallError::Unsupported));
	assert_eq!(messages(&store, &ctx, "stored")[0].status, ChatMessageStatus::Failed);
}
