//! An open product window and the sender share one entry, never a second history.

use super::*;
use crate::host_logic::session::SessionState;

const ACCOUNT: [u8; 32] = [7; 32];

fn signed_in() -> Arc<SessionState> {
	let session = SessionState::new();
	session.set_session(outbox_session(ACCOUNT));
	session
}

#[test]
fn pending_text_and_changes_go_in_order_without_registering_the_product_room() {
	let (_dir, store, ctx, _) = kept_room();
	let store = Arc::new(store);
	let services = room_services();
	let actions = services.chat_user_actions();
	assert!(actions.install(store.clone()), "this runtime owns the store");
	let _binding = actions.bind_outbox(&store, signed_in());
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
	assert!(actions.install(store.clone()), "this runtime owns the store");
	let _binding = actions.bind_outbox(&store, signed_in());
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
	finish(actions.register(&ctx.product_id, 8, ROOM)).unwrap();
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
