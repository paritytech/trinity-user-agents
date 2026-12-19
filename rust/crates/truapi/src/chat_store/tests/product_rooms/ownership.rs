//! Product windows and unanswered calls belong to the runtime that opened them.

use std::sync::{Arc, Weak, atomic::Ordering};

use futures::channel::oneshot;
use truapi::{
	CallError,
	latest::{
		ChatFeedUpdate, ChatMessageBody, ChatMessageStatus, ChatRoomConfig, ChatUserAction,
		ProductChatUserActionRequest,
	},
};

use super::{
	AnsweringWorker, ROOM, Screen, contact, create_room, finish, kept_room, key, messages,
	open_product_room, room_services, update, wait_until,
};
use crate::{
	Spawner, WorkerState,
	chat_store::{ChatStoreError, NativeChatSendRoute, NativeProductRoomActionOutcome},
	runtime::ChatUserActions,
	time::ManualTimer,
};

#[test]
fn takeover_closes_the_old_screen_and_isolates_the_new_cache_and_worker() {
	let (_dir, store, ctx, generation) = kept_room();
	let store = Arc::new(store);
	let first = room_services();
	let previous = first.chat_user_actions();
	assert!(previous.install(store.clone()), "the first runtime takes the store");
	let old_store = previous.worker_store().unwrap();
	let old_worker = Arc::new(AnsweringWorker::default());
	previous.link(&ctx.product_id, 8, old_worker.clone());
	previous.product_rooms_ready(&ctx.product_id, [8]);
	finish(previous.register(&ctx.product_id, 8, ROOM)).unwrap();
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
	assert!(current.install(store.clone()), "the next runtime takes the same store");
	previous.release();
	assert_eq!(finish(sent), Err(CallError::Cancelled));
	assert!(answer.is_canceled(), "the old result cannot populate the new screen");
	assert_eq!(finish(queued), Err(CallError::Unsupported));
	assert_eq!(finish(send("late")), Err(CallError::Unsupported));
	assert_eq!(old_worker.sent.lock().unwrap().len(), 1);
	assert_eq!(finish(previous.register(&ctx.product_id, 8, ROOM)), Err(CallError::Unsupported));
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
	assert!(previous.install(store.clone()), "the first runtime takes the store");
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
	assert!(next.chat_user_actions().install(store.clone()), "the second runtime takes over");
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
	assert!(first.install(store.clone()), "the first runtime takes the store");
	create_room(&store, &ctx, "stored", ChatRoomConfig::default()).unwrap();
	first.link(&ctx.product_id, 1, Arc::new(AnsweringWorker::default()));
	finish(first.register(&ctx.product_id, 1, "stored")).unwrap();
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
	assert!(next.chat_user_actions().install(store.clone()), "the second runtime takes over");
	assert_eq!(finish(queued), Err(CallError::Unsupported));
	assert_eq!(messages(&store, &ctx, "stored")[0].status, ChatMessageStatus::Failed);
}
