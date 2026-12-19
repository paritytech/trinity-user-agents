//! Delivery through the real store, a scripted Worker and a manual timer.

use super::*;
use crate::{
	chat_store::ChatOutboxSession,
	host_logic::session::{SessionInfo, SessionState},
};

const ACCOUNT: [u8; 32] = [7; 32];

fn session(account: [u8; 32]) -> Arc<SessionState> {
	let session = SessionState::new();
	session.set_session(SessionInfo {
		public_key: account,
		sso: None,
		root_entropy_source: None,
		identity_account_id: None,
		identity_chat_private_key: None,
		peer_device_enc_public_key: None,
		lite_username: None,
		full_username: None,
	});
	session
}

fn start(fixture: &Fixture) -> Arc<ChatOutboxSession> {
	fixture.session.set_session(session(ACCOUNT).current().unwrap());
	fixture.actions.bind_outbox(&fixture.store)
}

fn accepted() -> Answer {
	Ok(latest::ProductChatUserActionResponse::Acknowledged)
}

fn failures(fixture: &Fixture) -> Vec<u32> {
	block_on(fixture.store.outbox(&ACCOUNT, &fixture.ctx.product_id, ROOM))
		.unwrap()
		.into_iter()
		.map(|entry| entry.refusals)
		.collect()
}

#[test]
fn registering_a_new_worker_does_not_wait_for_the_previous_workers_answer() {
	use crate::test_support;

	let fixture = fixture();
	let first = fixture.ready_worker(1);
	let _binding = start(&fixture);
	fixture.send("first");
	wait_until(|| first.sent().len() == 1, "the first Worker holds the answer");
	let second = Arc::new(ScriptedWorker::default());
	let product = &fixture.ctx.product_id;
	fixture.actions.link(product, 2, second.clone());
	assert_eq!(
		test_support::finish(
			test_support::ANSWER_WAIT,
			fixture.actions.register(
				product,
				2,
				ROOM,
				fixture.actions.registration_scope(product, ROOM)
			)
		),
		Ok(())
	);
	fixture.send("second");
	assert!(second.sent().is_empty(), "the first verdict still orders this room");
	first.answer(accepted());
	wait_until(|| second.sent().len() == 1, "the next send uses the new registration");
	assert!(
		matches!(&second.sent()[0], ChatUserAction::NewMessage { message_id: Some(id), .. } if id == "second"),
		"the first send did not move to the new connection"
	);
	second.answer(accepted());
	wait_until(|| failures(&fixture).is_empty(), "both sends settled");
	assert_eq!(first.sent().len(), 1);
}

#[test]
fn redeclaration_expires_a_gated_edit_but_preserves_the_next_durable_send() {
	let fixture = fixture();
	let first = fixture.ready_worker(1);
	let _binding = start(&fixture);
	fixture.send("original");
	wait_until(|| first.sent().len() == 1, "the first send reached the Worker");
	first.answer(accepted());
	wait_until(|| failures(&fixture).is_empty(), "the original was accepted");
	fixture.send("blocking");
	wait_until(|| first.sent().len() == 2, "a durable send holds the room gate");
	let product = &fixture.ctx.product_id;
	block_on(fixture.store.edit_user_message(
		product,
		ROOM,
		"original",
		ChatMessageBody::Text { text: "draft".into() },
		Some(10),
	))
	.unwrap();
	fixture.send("waiting");
	fixture.declare_room();
	wait_until(
		|| block_on(fixture.store.search_messages(product, "original", 1)).unwrap().len() == 1,
		"the queued edit rolls back before the outstanding answer",
	);
	let second = fixture.ready_worker(2);
	first.answer(accepted());
	wait_until(|| !second.sent().is_empty(), "the durable send survives the declaration");
	assert!(
		matches!(&second.sent()[..], [ChatUserAction::NewMessage { message_id: Some(id), timestamp: Some(1), .. }] if id == "waiting"),
		"only the durable send resumes, under the original id and time"
	);
	second.answer(accepted());
	wait_until(|| failures(&fixture).is_empty(), "the send settled");
	assert_eq!(first.sent().len(), 2);
}

#[test]
fn an_edit_queued_behind_a_send_cannot_follow_the_next_account() {
	let fixture = fixture();
	let worker = fixture.ready_worker(1);
	let login = &fixture.session;
	let _binding = start(&fixture);
	fixture.send("accepted");
	wait_until(|| worker.sent().len() == 1, "the Worker receives the original");
	worker.answer(accepted());
	wait_until(|| failures(&fixture).is_empty(), "the original has left the outbox");
	fixture.send("blocking");
	wait_until(|| worker.sent().len() == 2, "the room gate is held by a pending send");
	let product = &fixture.ctx.product_id;
	let edit = ChatMessageBody::Text { text: "private".into() };
	block_on(fixture.store.edit_user_message(product, ROOM, "accepted", edit, Some(10))).unwrap();
	login.set_session(session([9; 32]).current().unwrap());
	let visible = || block_on(fixture.store.messages(product, ROOM, None, None)).unwrap();
	wait_until(|| visible().len() == 1, "refusing the unsent edit reveals the original");
	let original = visible().remove(0);
	assert_eq!(
		(original.body, original.status, original.revision),
		(ChatMessageBody::Text { text: "accepted".into() }, ChatMessageStatus::Sent, None)
	);
	assert_eq!(worker.sent().len(), 2, "no action reached the replacement session");
}

#[test]
fn signing_back_in_with_the_same_key_does_not_authorize_a_queued_action() {
	let fixture = fixture();
	let worker = fixture.ready_worker(1);
	let login = &fixture.session;
	let _binding = start(&fixture);
	fixture.send("original");
	wait_until(|| worker.sent().len() == 1, "the Worker receives the original");
	worker.answer(accepted());
	wait_until(|| failures(&fixture).is_empty(), "the original was accepted");
	let product = &fixture.ctx.product_id;
	let gate = queue::room_gate(
		&fixture.actions,
		ChatOutboxRoom { product_id: product.clone(), room_id: ROOM.into() },
	);
	let turn = block_on(gate.lock());
	block_on(fixture.store.place_user_reaction(product, ROOM, "original", "👍")).unwrap();
	login.clear_session();
	login.set_session(session(ACCOUNT).current().unwrap());
	drop(turn);
	wait_until(
		|| {
			block_on(fixture.store.messages(product, ROOM, None, None))
				.unwrap()
				.first()
				.is_some_and(|message| message.reactions.is_empty())
		},
		"the old session's unsent reaction is undone",
	);
	assert_eq!(worker.sent().len(), 1);
}

#[test]
fn a_dispatched_edit_keeps_its_actual_verdict_without_exposing_the_pending_overlay() {
	let fixture = fixture();
	let worker = fixture.ready_worker(1);
	let login = &fixture.session;
	let _binding = start(&fixture);
	fixture.send("original");
	wait_until(|| worker.sent().len() == 1, "the original reached the Worker");
	worker.answer(accepted());
	wait_until(|| failures(&fixture).is_empty(), "the original was accepted");
	let product = &fixture.ctx.product_id;
	block_on(fixture.store.edit_user_message(
		product,
		ROOM,
		"original",
		ChatMessageBody::Text { text: "draft".into() },
		Some(10),
	))
	.unwrap();
	wait_until(|| worker.sent().len() == 2, "the old session already dispatched the edit");
	login.set_session(session([9; 32]).current().unwrap());
	let search = || block_on(fixture.store.search_messages(product, "draft", 1)).unwrap();
	assert!(search().is_empty(), "the verdict is still outstanding");
	assert_eq!(block_on(fixture.store.room(product, ROOM)).unwrap().unwrap().last_message, None);
	worker.answer(accepted());
	wait_until(|| search().len() == 1, "the actual acceptance publishes the settled edit");
	assert_eq!(search()[0].status, ChatMessageStatus::Sent);
	assert_eq!(worker.sent().len(), 2);
}

#[test]
fn a_dispatched_outbox_edit_undoes_a_late_refusal_without_replaying_it() {
	let fixture = fixture();
	let worker = fixture.ready_worker(1);
	let binding = start(&fixture);
	let second = fixture.actions.bind_outbox(&fixture.store);
	assert!(Arc::ptr_eq(&binding, &second), "one sender serves both handles");
	fixture.send("original");
	wait_until(|| worker.sent().len() == 1, "the original is in flight");
	let product = &fixture.ctx.product_id;
	block_on(fixture.store.edit_user_message(
		product,
		ROOM,
		"original",
		ChatMessageBody::Text { text: "draft".into() },
		Some(10),
	))
	.unwrap();
	worker.answer(accepted());
	wait_until(|| worker.sent().len() == 2, "the outbox dispatched its follow-up edit");
	fixture.session.set_session(session([9; 32]).current().unwrap());
	worker.answer(Err(CallError::Domain(latest::ProductChatUserActionError::Rejected {
		reason: "not allowed".into(),
	})));
	wait_until(|| failures(&fixture).is_empty(), "the original account's change settled");
	fixture.session.set_session(session(ACCOUNT).current().unwrap());
	let rows = block_on(fixture.store.messages(product, ROOM, None, None)).unwrap();
	assert_eq!(rows[0].body, ChatMessageBody::Text { text: "original".into() });
	assert_eq!(worker.sent().len(), 2);
}

#[test]
fn a_lost_answer_retries_the_same_id_and_time_before_the_next_send() {
	let fixture = fixture();
	let worker = fixture.ready_worker(1);
	let _binding = start(&fixture);
	fixture.send("first");
	fixture.send("second");
	wait_until(
		|| worker.sent().len() == 1 && fixture.timer.sleeps() >= 2,
		"the answer timer starts",
	);
	let first = worker.sent()[0].clone();
	fixture.timer.advance(SEND_LIMIT);
	wait_until(|| fixture.timer.sleeps() >= 3, "the first retry is scheduled");
	assert_eq!(failures(&fixture), [1, 0]);
	fixture.timer.advance(Duration::from_secs(2));
	wait_until(|| worker.sent().len() == 2, "the retry reaches the Worker");
	assert_eq!(worker.sent(), [first.clone(), first]);
	let lost = worker.answers.lock().unwrap().remove(0);
	assert!(lost.send(accepted()).is_err(), "the late answer cannot settle the retry");
	worker.answer(accepted());
	wait_until(|| worker.sent().len() == 3, "the next send can now go");
	worker.answer(accepted());
	wait_until(|| failures(&fixture).is_empty(), "both sends settled");
	let rows = block_on(fixture.store.messages(&fixture.ctx.product_id, ROOM, None, None)).unwrap();
	assert_eq!(
		rows.iter().map(|row| (row.message_id.as_str(), row.status)).collect::<Vec<_>>(),
		[("first", ChatMessageStatus::Sent), ("second", ChatMessageStatus::Sent)]
	);
}

#[test]
fn a_receipt_wakes_the_next_send_without_waiting_for_the_answer_timeout() {
	let fixture = fixture();
	let worker = fixture.ready_worker(1);
	let _binding = start(&fixture);
	fixture.send("first");
	fixture.send("second");
	wait_until(|| worker.sent().len() == 1, "the Worker holds the first answer");
	let request = latest::HostChatUpdateFeedRequest {
		room_id: ROOM.into(),
		update: latest::ChatFeedUpdate::StatusChanged {
			message_id: "first".into(),
			status: ChatMessageStatus::Delivered,
		},
	};
	block_on(fixture.store.update_feed_atomic(&fixture.ctx, request)).unwrap();
	wait_until(|| worker.sent().len() == 2, "delivery unblocks the room without a timer tick");
	assert_eq!(fixture.status("first"), ChatMessageStatus::Delivered);
	let late = worker.answers.lock().unwrap().remove(0);
	assert!(late.send(accepted()).is_err(), "the receipt already settled this send");
	worker.answer(accepted());
	wait_until(|| failures(&fixture).is_empty(), "both entries left the outbox");
}

#[test]
fn a_missing_worker_costs_no_attempt_and_a_link_alone_does_not_register_the_room() {
	let fixture = fixture();
	let _binding = start(&fixture);
	fixture.send("pending");
	wait_until(|| fixture.timer.sleeps() > 0, "waiting for the Worker");
	fixture.timer.advance(WORKER_READY_LIMIT);
	wait_until(|| fixture.timer.sleeps() >= 2, "the send waits for the link");
	assert_eq!(failures(&fixture), [0]);
	let worker = Arc::new(ScriptedWorker::default());
	fixture.actions.link(&fixture.ctx.product_id, 8, worker.clone());
	wait_until(|| fixture.timer.sleeps() >= 3, "the link must register");
	fixture.timer.advance(WORKER_READY_LIMIT);
	wait_until(|| fixture.timer.sleeps() >= 4, "registration timeout starts the delay");
	assert_eq!(failures(&fixture), [1]);
	assert_eq!(worker.sent(), []);
	block_on(fixture.actions.register(
		&fixture.ctx.product_id,
		8,
		ROOM,
		fixture.actions.registration_scope(&fixture.ctx.product_id, ROOM),
	))
	.unwrap();
	fixture.timer.advance(Duration::from_secs(2));
	wait_until(|| worker.sent().len() == 1, "the registered Worker gets the message");
	worker.answer(accepted());
	wait_until(|| failures(&fixture).is_empty(), "the Worker took the send");
}

#[test]
fn takeover_resumes_only_for_the_original_account_on_the_new_owners_worker() {
	let fixture = fixture();
	let first_binding = start(&fixture);
	let first = fixture.ready_worker(1);
	fixture.send("pending");
	wait_until(|| first.sent().len() == 1, "the old runtime dispatched the message");
	let replacement = fixture.next_runtime();
	let other = session([9; 32]);
	assert!(replacement.install(fixture.store.clone(), other.clone()), "a new runtime takes over");
	let _binding = replacement.bind_outbox(&fixture.store);
	let second = Arc::new(ScriptedWorker::default());
	replacement.link(&fixture.ctx.product_id, 2, second.clone());
	block_on(replacement.register(
		&fixture.ctx.product_id,
		2,
		ROOM,
		replacement.registration_scope(&fixture.ctx.product_id, ROOM),
	))
	.unwrap();
	assert!(!first_binding.is_current(), "the retired runtime cannot read the outbox");
	assert_eq!(
		block_on(fixture.store.messages(&fixture.ctx.product_id, ROOM, None, None)).unwrap(),
		[]
	);
	assert_eq!(second.sent(), []);
	other.clear_session();
	other.set_session(session(ACCOUNT).current().unwrap());
	wait_until(|| second.sent().len() == 1, "sign-in restarts the pending room");
	assert_eq!(first.sent(), second.sent());
	second.answer(accepted());
	wait_until(|| failures(&fixture).is_empty(), "only the current runtime settles the message");
}

#[test]
fn reopening_the_database_resumes_the_persisted_message_only_after_registration() {
	let fixture = fixture();
	let binding = start(&fixture);
	let first = fixture.ready_worker(1);
	fixture.send("pending");
	wait_until(|| first.sent().len() == 1, "the Worker received the first attempt");
	first.answer(Err(CallError::HostFailure { reason: "offline".into() }));
	wait_until(|| failures(&fixture) == [1], "the first failure committed before shutdown");
	fixture.actions.release();
	drop(binding);
	block_on(fixture.store.close()).unwrap();
	let reopened = Arc::new(
		block_on(SqliteChatStore::open(&fixture._dir.path().join("chat.sqlite3"))).unwrap(),
	);
	let actions = fixture.next_runtime();
	assert!(
		actions.install(reopened.clone(), session(ACCOUNT)),
		"the restarted runtime owns the store"
	);
	let _binding = actions.bind_outbox(&reopened);
	let worker = Arc::new(ScriptedWorker::default());
	actions.link(&fixture.ctx.product_id, 2, worker.clone());
	let entries = block_on(reopened.outbox(&ACCOUNT, &fixture.ctx.product_id, ROOM)).unwrap();
	assert_eq!(entries[0].refusals, 1, "a restart cannot reset the retry budget");
	assert!(worker.sent().is_empty(), "a link is not a room registration");
	block_on(actions.register(
		&fixture.ctx.product_id,
		2,
		ROOM,
		actions.registration_scope(&fixture.ctx.product_id, ROOM),
	))
	.unwrap();
	wait_until(|| worker.sent().len() == 1, "startup discovers the persisted room");
	assert_eq!(first.sent(), worker.sent(), "the retry keeps the exact original request");
	assert_eq!(
		worker.sent(),
		[ChatUserAction::NewMessage {
			message_id: Some("pending".into()),
			timestamp: Some(1),
			reply_to: None,
			body: ChatMessageBody::Text { text: "pending".into() },
		}]
	);
	worker.answer(accepted());
	wait_until(
		|| block_on(reopened.outbox_rooms(&ACCOUNT)).unwrap().is_empty(),
		"the send settled",
	);
}
