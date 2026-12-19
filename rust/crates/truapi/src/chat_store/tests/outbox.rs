//! The outbox in the chat database: what waits survives a restart, goes in
//! order once for the account that sent it, and leaves no history behind.

use truapi::latest::{ChatMessageStatus, ChatUserAction};

use super::*;
use crate::{
	chat_store::{
		dao,
		user_actions::{acted_message, insert_user_message},
	},
	host_logic::{
		chat_rooms::{
			ChatOutboxBinding, ChatOutboxEntry, ChatOutboxFailure, ChatOutboxRoute,
			ChatOutboxState, ChatOutboxStatus, ChatOutboxStep, ChatRoomStorage, ProductReason,
		},
		session::SessionState,
	},
};

const PRODUCT: &str = "outbox.dot";

/// The root account public key of the signed-in session.
const ACCOUNT: [u8; 32] = [7; 32];

/// Another account, signed in on the same device later.
const OTHER_ACCOUNT: [u8; 32] = [9; 32];

fn text(text: &str) -> ChatMessageBody {
	ChatMessageBody::Text { text: text.into() }
}

/// Make `ROOM` of `PRODUCT` a room whose messages the product keeps, at a new
/// configuration generation.
fn keep_in_product(store: &SqliteChatStore) -> ProductContext {
	let ctx = product_ctx(PRODUCT);
	create_room(store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	configure(store, &ctx, ChatRoomStorage::Product);
	ctx
}

/// Declare `ROOM` again with the configuration of `storage`, as a
/// `createRoom` that changes it does once the host takes such rooms: the
/// generation moves on and the registration ends.
fn configure(store: &SqliteChatStore, ctx: &ProductContext, storage: ChatRoomStorage) {
	let product_source = storage == ChatRoomStorage::Product;
	let config = ChatRoomConfig { product_source, reaction_details: false }.encode();
	let room_key = product_chat_key(&ctx.product_id, ROOM);
	block_on(store.shared.db.write(move |tx| {
		tx.execute(
			r#"
				UPDATE chat_rooms
				SET config = ?1, config_generation = config_generation + 1, user_actions = 0
				WHERE chat_key = ?2
			"#,
			params![config, room_key],
		)?;
		Ok(())
	}))
	.unwrap();
}

/// A room of `PRODUCT` the host stores, registered for user actions, in a
/// store that hands its other user actions nowhere.
fn host_room(store: &SqliteChatStore) -> ProductContext {
	let ctx = product_ctx(PRODUCT);
	let owner =
		store.install_user_actions(Box::new(|_| None), signed_in(), ProductRoomRoutes::default());
	create_room(store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	assert_eq!(
		block_on(store.register_user_actions(&ctx.product_id, ROOM, owner)),
		Ok(UserActionRegistration::Registered)
	);
	ctx
}

/// Send a text that names `label` as `account`, in a room the product keeps.
fn enqueue_as(
	store: &SqliteChatStore,
	account: &[u8; 32],
	ctx: &ProductContext,
	label: &str,
) -> ChatOutboxEntry {
	let body = text(&format!("text of {label}"));
	block_on(store.enqueue_product_message(account, &ctx.product_id, ROOM, body, None))
		.expect("the message waits in the outbox")
}

fn enqueue(store: &SqliteChatStore, ctx: &ProductContext, label: &str) -> ChatOutboxEntry {
	enqueue_as(store, &ACCOUNT, ctx, label)
}

/// The `NewMessage` that sends `entry`, whose text names `label`.
fn new_message(entry: &ChatOutboxEntry, label: &str) -> ChatUserAction {
	ChatUserAction::NewMessage {
		body: text(&format!("text of {label}")),
		reply_to: None,
		message_id: Some(entry.message_id.clone()),
		timestamp: Some(entry.sent_at),
	}
}

/// Keep `entry` of `ACCOUNT` in the outbox of `ROOM`, for the stored message
/// `stored_id` when given.
fn hold(
	store: &SqliteChatStore,
	ctx: &ProductContext,
	entry: ChatOutboxEntry,
	stored_id: Option<&str>,
) {
	let chat_key = product_chat_key(&ctx.product_id, ROOM);
	let stored_id = stored_id.map(str::to_owned);
	block_on(store.write(move |conn| {
		let message = stored_id.map(|stored_id| acted_message(conn, stored_id)).transpose()?;
		crate::chat_store::outbox::insert_entry(conn, &ACCOUNT, &chat_key, &entry, message.as_ref())
	}))
	.expect("the outbox holds the entry");
}

/// Keep `id`, a message of the user the room stores, in its outbox.
fn hold_stored(store: &SqliteChatStore, ctx: &ProductContext, id: &str) {
	let body = text(&format!("text of {id}"));
	block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some(id.into()),
		body.clone(),
		None,
		Some(1_700_000_000_000),
	))
	.expect("the user message is stored");
	if store.signed_in_account().is_some() {
		return;
	}
	let binding = ChatOutboxBinding {
		storage: ChatRoomStorage::Host,
		generation: room(store, ctx, ROOM).expect("the room exists").config_generation,
	};
	let entry = ChatOutboxEntry::new(id.into(), binding, 1_700_000_000_000, body, None);
	hold(store, ctx, entry, Some(id));
}

fn outbox_of(store: &SqliteChatStore, ctx: &ProductContext) -> Vec<ChatOutboxEntry> {
	block_on(store.outbox(&ACCOUNT, &ctx.product_id, ROOM)).expect("the outbox reads")
}

fn next_of(store: &SqliteChatStore, ctx: &ProductContext) -> Option<ChatOutboxNext> {
	block_on(store.outbox_next(&ACCOUNT, &ctx.product_id, ROOM)).expect("the outbox reads")
}

fn rooms_of(store: &SqliteChatStore, account: &[u8; 32]) -> Vec<ChatOutboxRoom> {
	block_on(store.outbox_rooms(account)).expect("the outbox reads")
}

fn settle(
	store: &SqliteChatStore,
	ctx: &ProductContext,
	sent: &ChatOutboxNext,
	step: ChatOutboxStep,
) {
	block_on(store.settle_outbox_action(
		&ctx.product_id,
		ROOM,
		sent.clone(),
		step,
		&Default::default(),
	))
	.expect("the store keeps the answer");
}

fn taken() -> ChatOutboxStep {
	ChatOutboxStep::Taken { created: None }
}

/// Send every action that waits, each taken by the product, and give them.
fn send_all(store: &SqliteChatStore, ctx: &ProductContext) -> Vec<ChatUserAction> {
	let mut sent = Vec::new();
	while let Some(next) = next_of(store, ctx) {
		assert!(sent.len() < 16, "a taken action must never come back");
		settle(store, ctx, &next, taken());
		sent.push(next.action);
	}
	sent
}

fn status_of(store: &SqliteChatStore, ctx: &ProductContext, id: &str) -> ChatMessageStatus {
	messages(store, ctx, ROOM)
		.into_iter()
		.find(|message| message.message_id == id)
		.expect("the message is stored")
		.status
}

#[test]
fn a_message_waits_across_a_restart_and_goes_once_under_its_id() {
	// What the user sent must reach the product after the app stopped, under
	// the id and time the user's view showed, and then leave the outbox so
	// the host keeps no copy of a room the product keeps.
	let (_dir, path, store) = open_store();
	let ctx = keep_in_product(&store);
	let entry = enqueue(&store, &ctx, "m1");
	block_on(store.close()).unwrap();
	let store = block_on(SqliteChatStore::open(&path)).unwrap();

	let waiting = (outbox_of(&store, &ctx), rooms_of(&store, &ACCOUNT));
	let first = next_of(&store, &ctx).expect("the message waits");
	settle(&store, &ctx, &first, taken());

	assert_eq!(
		(waiting, first.action, first.route, outbox_of(&store, &ctx), next_of(&store, &ctx)),
		(
			(
				vec![entry.clone()],
				vec![ChatOutboxRoom { product_id: ctx.product_id.clone(), room_id: ROOM.into() }],
			),
			new_message(&entry, "m1"),
			ChatOutboxRoute::Send,
			vec![],
			None,
		)
	);
}

#[test]
fn another_accounts_messages_neither_show_nor_go() {
	// A message must never reach the product under the session of an account
	// that did not write it.
	let (_dir, _path, store) = open_store();
	let ctx = keep_in_product(&store);
	let theirs = enqueue_as(&store, &OTHER_ACCOUNT, &ctx, "theirs");
	let mine = enqueue(&store, &ctx, "mine");

	let edited = block_on(store.edit_outbox_message(
		&ACCOUNT,
		&ctx.product_id,
		ROOM,
		&theirs.message_id,
		text("x"),
		5,
	));
	let shown: Vec<String> =
		outbox_of(&store, &ctx).into_iter().map(|entry| entry.message_id).collect();
	let sent = send_all(&store, &ctx);

	assert_eq!(
		(edited, shown, sent, rooms_of(&store, &ACCOUNT), rooms_of(&store, &OTHER_ACCOUNT).len()),
		(Ok(false), vec![mine.message_id.clone()], vec![new_message(&mine, "mine")], vec![], 1)
	);
}

#[test]
fn changes_on_a_waiting_message_survive_a_restart_and_go_after_it() {
	let (_dir, path, store) = open_store();
	let ctx = keep_in_product(&store);
	let entry = enqueue(&store, &ctx, "m1");
	let (product, message) = (&ctx.product_id, entry.message_id.as_str());
	let held = [
		block_on(store.edit_outbox_message(&ACCOUNT, product, ROOM, message, text("edited"), 5)),
		block_on(store.place_outbox_reaction(&ACCOUNT, product, ROOM, message, "👍")),
		block_on(store.place_outbox_reaction(&ACCOUNT, product, ROOM, message, "🔥")),
		block_on(store.remove_outbox_reaction(&ACCOUNT, product, ROOM, message, "🔥")),
		block_on(store.edit_outbox_message(&ACCOUNT, product, ROOM, "elsewhere", text("x"), 5)),
	];
	block_on(store.close()).unwrap();
	let store = block_on(SqliteChatStore::open(&path)).unwrap();

	let sent = send_all(&store, &ctx);

	assert_eq!(
		(held, sent, outbox_of(&store, &ctx)),
		(
			[Ok(true), Ok(true), Ok(true), Ok(true), Ok(false)],
			vec![
				new_message(&entry, "m1"),
				ChatUserAction::EditMessage {
					message_id: entry.message_id.clone(),
					body: text("edited"),
				},
				ChatUserAction::ReactionPlaced {
					message_id: entry.message_id.clone(),
					emoji: "👍".into(),
				},
			],
			vec![],
		)
	);
}

#[test]
fn an_entry_with_nothing_left_to_send_goes_before_the_next_action() {
	// A reaction placed and removed after the message went leaves nothing to
	// send. The entry must not keep its room waiting forever.
	let (_dir, _path, store) = open_store();
	let ctx = keep_in_product(&store);
	let entry = enqueue(&store, &ctx, "m1");
	let (product, message) = (&ctx.product_id, entry.message_id.as_str());
	let first = next_of(&store, &ctx).expect("the message waits");
	block_on(store.place_outbox_reaction(&ACCOUNT, product, ROOM, message, "👍")).unwrap();
	settle(&store, &ctx, &first, taken());
	block_on(store.remove_outbox_reaction(&ACCOUNT, product, ROOM, message, "👍")).unwrap();
	let waiting = rooms_of(&store, &ACCOUNT).len();

	assert_eq!(
		(waiting, next_of(&store, &ctx), rooms_of(&store, &ACCOUNT), outbox_of(&store, &ctx)),
		(1, None, vec![], vec![])
	);
}

#[test]
fn a_refused_message_stays_failed_and_holds_back_no_other() {
	let (_dir, _path, store) = open_store();
	let ctx = keep_in_product(&store);
	let refused = enqueue(&store, &ctx, "m1");
	let following = enqueue(&store, &ctx, "m2");
	let mut open = store.subscribe_refusals(&ctx.product_id, ROOM);
	let first = next_of(&store, &ctx).expect("the first message waits");
	settle(
		&store,
		&ctx,
		&first,
		ChatOutboxStep::Refused {
			reason: "the product rejected the action",
			product_reason: ProductReason::new("too long"),
		},
	);

	let product = &ctx.product_id;
	let second = next_of(&store, &ctx).map(|next| next.action);
	let _binding = bind_account(&store);
	let native = native(&store);
	let retried = block_on(native.retry_outbox_message(
		product.clone(),
		ROOM.into(),
		refused.message_id.clone(),
	));
	let states: Vec<(String, ChatOutboxState)> = outbox_of(&store, &ctx)
		.into_iter()
		.map(|entry| (entry.message_id, entry.state))
		.collect();
	let discarded = block_on(native.discard_outbox_message(
		product.clone(),
		ROOM.into(),
		refused.message_id.clone(),
	));
	let on_its_way = block_on(native.discard_outbox_message(
		product.clone(),
		ROOM.into(),
		following.message_id.clone(),
	));

	assert_eq!(
		(second, retried, states, discarded, on_its_way, open.try_recv().ok()),
		(
			Some(new_message(&following, "m2")),
			Ok(false),
			vec![
				(
					refused.message_id.clone(),
					ChatOutboxState::Failed(ChatOutboxFailure::Refused {
						product_reason: ProductReason::new("too long"),
					}),
				),
				(following.message_id.clone(), ChatOutboxState::Sending),
			],
			Ok(true),
			Ok(false),
			Some(NativeChatRefusal {
				message_id: refused.message_id.clone(),
				action: NativeChatRefusedAction::Message,
				reason: Some("too long".into()),
			}),
		)
	);
}

#[test]
fn a_room_that_changes_and_changes_back_sends_none_of_its_old_work() {
	// Old work must never go on new terms, even when the configuration comes
	// back to what it was: the generation moved on twice. The unsent message
	// keeps its text for the user, a late answer to it settles nothing, and
	// what the user sends on the new terms still goes.
	let (_dir, _path, store) = open_store();
	let ctx = keep_in_product(&store);
	let old = enqueue(&store, &ctx, "m1");
	let sent = next_of(&store, &ctx).expect("the message waits");
	configure(&store, &ctx, ChatRoomStorage::Host);
	configure(&store, &ctx, ChatRoomStorage::Product);

	settle(&store, &ctx, &sent, taken());
	let after_answer = next_of(&store, &ctx);
	let fresh = enqueue(&store, &ctx, "m2");
	let next = next_of(&store, &ctx).expect("the new message waits");
	let states: Vec<(String, ChatOutboxState, ChatMessageBody)> = outbox_of(&store, &ctx)
		.into_iter()
		.map(|entry| (entry.message_id, entry.state, entry.body))
		.collect();

	assert_eq!(
		(after_answer, next.action, next.binding.generation, states),
		(
			None,
			new_message(&fresh, "m2"),
			sent.binding.generation + 2,
			vec![
				(
					old.message_id.clone(),
					ChatOutboxState::Failed(ChatOutboxFailure::Stale),
					text("text of m1")
				),
				(fresh.message_id.clone(), ChatOutboxState::Sending, text("text of m2")),
			],
		)
	);
}

#[test]
fn a_declaration_that_keeps_the_configuration_resumes_after_registration() {
	// A Worker that starts again declares its room with the same
	// configuration. That ends only the registration: the waiting message
	// goes once the room is registered again, as the same entry.
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	hold_stored(&store, &ctx, "m1");
	let before = next_of(&store, &ctx).expect("the message waits");

	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	let unregistered = next_of(&store, &ctx).map(|next| next.route);
	let owner = store.user_action_owner().unwrap();
	assert_eq!(
		block_on(store.register_user_actions(&ctx.product_id, ROOM, owner)),
		Ok(UserActionRegistration::Registered)
	);
	let after = next_of(&store, &ctx);

	assert_eq!((unregistered, after), (Some(ChatOutboxRoute::AwaitRegistration), Some(before)));
}

#[test]
fn a_host_stored_message_whose_room_changed_fails_and_holds_back_nothing() {
	// The message the product did not have fails; the one it had keeps its
	// status, and the edit that waited on it does not go on the new terms.
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	hold_stored(&store, &ctx, "m1");
	hold_stored(&store, &ctx, "m2");
	let first = next_of(&store, &ctx).expect("the first message waits");
	settle(&store, &ctx, &first, taken());
	let mut edited =
		ChatOutboxEntry::new("m1".into(), first.binding, 1_700_000_000_000, text("m1"), None);
	edited.state = ChatOutboxState::Taken;
	edited.edit(text("edited"), 5);
	hold(&store, &ctx, edited, Some("m1"));
	configure(&store, &ctx, ChatRoomStorage::Product);

	let next = next_of(&store, &ctx);
	let states: Vec<(String, ChatOutboxState)> = outbox_of(&store, &ctx)
		.into_iter()
		.map(|entry| (entry.message_id, entry.state))
		.collect();

	assert_eq!(
		(next, states, status_of(&store, &ctx, "m1"), status_of(&store, &ctx, "m2")),
		(
			None,
			vec![("m2".into(), ChatOutboxState::Failed(ChatOutboxFailure::Stale))],
			ChatMessageStatus::Sent,
			ChatMessageStatus::Failed,
		)
	);
}

/// Queue an edit before the product accepts the send. Without a waiting
/// change, acceptance removes the entry and later edits bypass the outbox.
fn queue_edit(store: &SqliteChatStore, ctx: &ProductContext, body: &str) -> Vec<NativeChatMessage> {
	hold_stored(store, ctx, "pending");
	let send = next_of(store, ctx).unwrap();
	let mut accepted = messages(store, ctx, ROOM);
	accepted[0].status = ChatMessageStatus::Sent;
	accepted[0].outbox = None;
	block_on(store.edit_user_message(&ctx.product_id, ROOM, "pending", text(body), Some(10)))
		.unwrap();
	settle(store, ctx, &send, taken());
	accepted
}

#[test]
fn a_change_of_terms_leaves_no_unsent_change_in_the_history() {
	// The product never had the edit or the reaction that waited when the
	// room changed its terms. Once the entry goes, no account, the writer
	// included, may see them as settled history.
	let (_dir, _path, mut store) = open_store();
	store.room_support.reaction_details = true;
	let ctx = host_room(&store);
	let session = owner_session(&store);
	session.set_session(outbox_session(ACCOUNT));
	let _binding = bind_session(&store, session.clone());
	let accepted = queue_edit(&store, &ctx, "unsent");
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "pending", "👍")).unwrap();
	assert_ne!(messages(&store, &ctx, ROOM), accepted, "the writer sees the changes on their way");

	let details = ChatRoomConfig { product_source: false, reaction_details: true };
	create_room(&store, &ctx, ROOM, details).unwrap();
	let writer = messages(&store, &ctx, ROOM);
	session.set_session(outbox_session(OTHER_ACCOUNT));
	let other = messages(&store, &ctx, ROOM);

	assert_eq!(
		(outbox_of(&store, &ctx), next_of(&store, &ctx), writer, other),
		(vec![], None, accepted.clone(), accepted)
	);
}

#[test]
fn a_change_of_terms_keeps_only_an_edit_the_product_may_have() {
	// An edit whose call started and whose answer is lost may have reached the
	// product, so it stays. One claimed but never handed to a Worker did not,
	// and neither did the reaction queued behind it: both go.
	for started in [true, false] {
		let (_dir, _path, mut store) = open_store();
		store.room_support.reaction_details = true;
		let ctx = host_room(&store);
		let _binding = bind_account(&store);
		let accepted = queue_edit(&store, &ctx, "claimed");
		let edited = messages(&store, &ctx, ROOM);
		let edit = next_of(&store, &ctx).unwrap();
		let room = ChatOutboxRoom { product_id: ctx.product_id.clone(), room_id: ROOM.into() };
		let session = owner_session(&store).lifetime().unwrap();
		let dispatch = block_on(store.start_outbox_action(&room, &edit, &session, |_, _, _| {
			if started { Some(Box::pin(async { core::future::pending().await })) } else { None }
		}))
		.unwrap();
		assert_eq!(matches!(dispatch, OutboxDispatch::Started(_)), started);
		block_on(store.place_user_reaction(&ctx.product_id, ROOM, "pending", "👍")).unwrap();

		let details = ChatRoomConfig { product_source: false, reaction_details: true };
		create_room(&store, &ctx, ROOM, details).unwrap();
		if started {
			let lost = ChatOutboxStep::GaveUp { reason: "the product did not answer in time" };
			settle(&store, &ctx, &edit, lost);
		}

		let expected = if started { edited } else { accepted };
		assert_eq!((outbox_of(&store, &ctx), messages(&store, &ctx, ROOM)), (vec![], expected));
	}
}

/// Whether this process still holds the proof that the claim `seq` never
/// reached a Worker.
fn unsent_claim(store: &SqliteChatStore, seq: i64) -> bool {
	store.shared.undispatched.lock().unwrap().contains(&seq)
}

/// An edit of `pending`, a message the product took in a host-stored room,
/// claimed for sending but never handed to a Worker.
fn claim_without_worker(store: &SqliteChatStore, ctx: &ProductContext) -> ChatOutboxNext {
	queue_edit(store, ctx, "claimed");
	let edit = next_of(store, ctx).unwrap();
	let room = ChatOutboxRoom { product_id: ctx.product_id.clone(), room_id: ROOM.into() };
	let session = owner_session(store).lifetime().unwrap();
	let dispatch = block_on(store.start_outbox_action(&room, &edit, &session, |_, _, _| None));
	assert!(matches!(dispatch, Ok(OutboxDispatch::NoWorker)), "the call never started");
	edit
}

#[test]
fn a_claim_retired_with_its_room_terms_is_forgotten_once_the_change_commits() {
	// A Worker that keeps restarting with new terms must not grow the proofs
	// this process keeps for the life of the store.
	let (_dir, _path, mut store) = open_store();
	store.room_support.reaction_details = true;
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	let edit = claim_without_worker(&store, &ctx);

	let details = ChatRoomConfig { product_source: false, reaction_details: true };
	create_room(&store, &ctx, ROOM, details).unwrap();
	let next = next_of(&store, &ctx);

	assert_eq!((next, unsent_claim(&store, edit.seq)), (None, false));
}

#[test]
fn a_rolled_back_change_of_terms_keeps_an_unsent_claim_unsent() {
	// The room change that would retire the claim did not commit, so the
	// edit is still waiting and must still go, not count as a lost answer.
	let (_dir, _path, mut store) = open_store();
	store.room_support.reaction_details = true;
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	let edit = claim_without_worker(&store, &ctx);
	let edited = messages(&store, &ctx, ROOM);
	let fault = |sql: &'static str| {
		block_on(store.write(move |conn| {
			conn.execute_batch(sql)?;
			Ok(())
		}))
		.unwrap()
	};

	fault(
		r#"
		CREATE TRIGGER abort_retire AFTER DELETE ON chat_outbox
		BEGIN SELECT RAISE(ABORT, 'interrupted room change'); END;
	"#,
	);
	let details = ChatRoomConfig { product_source: false, reaction_details: true };
	let changed = create_room(&store, &ctx, ROOM, details);
	fault("DROP TRIGGER abort_retire;");

	assert!(changed.is_err(), "the room change must roll back");
	assert_eq!(
		(unsent_claim(&store, edit.seq), messages(&store, &ctx, ROOM)),
		(true, edited),
		"the rolled back change neither forgets the claim nor touches the message"
	);
	assert_eq!(next_of(&store, &ctx), Some(edit));
}

/// The configuration of `ROOM` that turns on reaction details and keeps the
/// host storing its messages.
const DETAILS: ChatRoomConfig = ChatRoomConfig { product_source: false, reaction_details: true };

/// `pending`, a message the product took in a host-stored room, with its edit
/// to `body` on its way to a Worker that has not answered yet. Answers the
/// messages as the product had them before the edit, and the edit as sent.
fn dispatch_edit(
	store: &SqliteChatStore,
	ctx: &ProductContext,
	body: &str,
) -> (Vec<NativeChatMessage>, ChatOutboxNext) {
	let accepted = queue_edit(store, ctx, body);
	let edit = next_of(store, ctx).unwrap();
	let room = ChatOutboxRoom { product_id: ctx.product_id.clone(), room_id: ROOM.into() };
	let session = owner_session(store).lifetime().unwrap();
	let dispatch = block_on(store.start_outbox_action(&room, &edit, &session, |_, _, _| {
		Some(Box::pin(async { core::future::pending().await }))
	}));
	assert!(matches!(dispatch, Ok(OutboxDispatch::Started(_))), "the call started");
	(accepted, edit)
}

fn rejected() -> ChatOutboxStep {
	ChatOutboxStep::Refused { reason: "the product rejected the action", product_reason: None }
}

/// The answer to a change the product proved it did not apply.
fn denied() -> ChatOutboxStep {
	ChatOutboxStep::Retry {
		reason: "the product denied the action",
		refusals: 1,
		after: crate::host_logic::chat_rooms::ChatOutboxWait::Delay,
	}
}

#[test]
fn an_edit_back_to_the_sent_text_leaves_no_unsent_text_in_the_history() {
	// The user edits to B, which goes, then to C and back to B before the
	// answer. The product never had C. Whether B is taken, its answer is
	// lost or a later read recovers it, and with or without a room change
	// that keeps the history, no account may see C as the revision.
	let original = text("text of pending");
	for (between, last) in [(20, 30), (10, 10), (u64::MAX, u64::MAX)] {
		for change_of_terms in [false, true] {
			for answer in ["taken", "lost", "recovered"] {
				let (_dir, _path, mut store) = open_store();
				store.room_support.reaction_details = true;
				let ctx = host_room(&store);
				let _binding = bind_account(&store);
				let session = owner_session(&store);
				let (_accepted, edit) = dispatch_edit(&store, &ctx, "B");
				for (body, edited_at) in [("C", between), ("B", last)] {
					block_on(store.edit_user_message(
						&ctx.product_id,
						ROOM,
						"pending",
						text(body),
						Some(edited_at),
					))
					.unwrap();
				}
				if change_of_terms {
					create_room(&store, &ctx, ROOM, DETAILS).unwrap();
				}
				let lost = ChatOutboxStep::GaveUp { reason: "the product did not answer in time" };
				match answer {
					"taken" => settle(&store, &ctx, &edit, taken()),
					"lost" => settle(&store, &ctx, &edit, lost),
					_ => assert_eq!(next_of(&store, &ctx), None),
				}

				let mark = Some(dao::to_u64(dao::to_i64(last)));
				let revision = Some(NativeChatRevision { body: original.clone(), edited_at: None });
				for account in [ACCOUNT, OTHER_ACCOUNT] {
					session.set_session(outbox_session(account));
					let shown = messages(&store, &ctx, ROOM).remove(0);
					let summary = room(&store, &ctx, ROOM).unwrap();
					let preview = summary.last_message.unwrap();
					assert_eq!(
						(shown.body, shown.edited_at, shown.revision),
						(text("B"), mark, revision.clone()),
						"{between}/{last}, room change {change_of_terms}, {answer}"
					);
					assert_eq!(
						(preview.body, preview.edited_at, summary.last_revision),
						(text("B"), mark, revision.clone())
					);
				}
				assert_eq!(outbox_of(&store, &ctx), vec![]);
			}
		}
	}
}

#[test]
fn a_known_refusal_after_a_change_of_terms_still_undoes_the_edit() {
	// The host has the Worker's refusal, but the product's createRoom takes
	// the store before the answer is written. The refusal is known, so the
	// edit must not stay as history, and nothing goes again on the new terms.
	for step in [rejected(), denied()] {
		let (_dir, _path, mut store) = open_store();
		store.room_support.reaction_details = true;
		let ctx = host_room(&store);
		let _binding = bind_account(&store);
		let (accepted, edit) = dispatch_edit(&store, &ctx, "refused");

		create_room(&store, &ctx, ROOM, DETAILS).unwrap();
		settle(&store, &ctx, &edit, step);

		assert_eq!(
			(outbox_of(&store, &ctx), next_of(&store, &ctx), messages(&store, &ctx, ROOM)),
			(vec![], None, accepted)
		);
	}
}

#[test]
fn a_late_answer_settles_only_the_change_it_answers() {
	// A newer edit at the same time and a reaction queued behind the answered
	// edit never left the host. Whatever the answer, they go, and the message
	// shows the answered edit only if the product may have it.
	let lost = ChatOutboxStep::GaveUp { reason: "the product did not answer in time" };
	let cases = [(rejected(), false), (denied(), false), (taken(), true), (lost, true)];
	for (step, kept) in cases {
		let (_dir, _path, mut store) = open_store();
		store.room_support.reaction_details = true;
		let ctx = host_room(&store);
		let _binding = bind_account(&store);
		let (accepted, edit) = dispatch_edit(&store, &ctx, "answered");
		let answered = messages(&store, &ctx, ROOM);
		block_on(store.edit_user_message(
			&ctx.product_id,
			ROOM,
			"pending",
			text("newer"),
			Some(10),
		))
		.unwrap();
		block_on(store.place_user_reaction(&ctx.product_id, ROOM, "pending", "👍")).unwrap();

		create_room(&store, &ctx, ROOM, DETAILS).unwrap();
		settle(&store, &ctx, &edit, step);

		let expected = if kept { answered } else { accepted };
		assert_eq!((outbox_of(&store, &ctx), messages(&store, &ctx, ROOM)), (vec![], expected));
	}
}

#[test]
fn a_change_awaiting_its_answer_stays_private_to_its_account() {
	// Until the answer settles, the edit is still the writer's pending
	// change. Another account sees the message only as the product has it.
	let (_dir, _path, mut store) = open_store();
	store.room_support.reaction_details = true;
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	let session = owner_session(&store);
	let (accepted, edit) = dispatch_edit(&store, &ctx, "refused");

	create_room(&store, &ctx, ROOM, DETAILS).unwrap();
	session.set_session(outbox_session(OTHER_ACCOUNT));
	let waiting = messages(&store, &ctx, ROOM);
	settle(&store, &ctx, &edit, rejected());
	let settled = messages(&store, &ctx, ROOM);

	assert_eq!((waiting, settled), (vec![], accepted));
}

#[test]
fn a_lost_sender_leaves_a_change_of_terms_to_the_next_outbox_read() {
	// No answer comes after a crash or a takeover. The next read settles the
	// change as one the product may have applied, and a later answer for it
	// changes nothing.
	let (_dir, _path, mut store) = open_store();
	store.room_support.reaction_details = true;
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	let (_accepted, edit) = dispatch_edit(&store, &ctx, "maybe taken");
	let answered = messages(&store, &ctx, ROOM);
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "pending", "👍")).unwrap();

	create_room(&store, &ctx, ROOM, DETAILS).unwrap();
	let next = next_of(&store, &ctx);
	settle(&store, &ctx, &edit, rejected());

	assert_eq!(
		(next, outbox_of(&store, &ctx), messages(&store, &ctx, ROOM)),
		(None, vec![], answered)
	);
}

#[test]
fn an_answer_after_the_room_switched_its_source_writes_nothing() {
	// The product kept the room's messages after the change was retired and
	// before its answer came. The host no longer stores the message, so the
	// late refusal has nothing to undo and writes nothing.
	let (_dir, _path, mut store) = open_store();
	store.room_support.reaction_details = true;
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	let (_accepted, edit) = dispatch_edit(&store, &ctx, "refused");

	create_room(&store, &ctx, ROOM, DETAILS).unwrap();
	let sourced = ChatRoomConfig { product_source: true, reaction_details: true };
	create_room(&store, &ctx, ROOM, sourced).unwrap();
	settle(&store, &ctx, &edit, rejected());
	let stored: i64 = block_on(store.read(|conn| {
		Ok(conn.query_row("SELECT COUNT(*) FROM chat_messages", [], |row| row.get(0))?)
	}))
	.unwrap();

	assert_eq!((outbox_of(&store, &ctx), next_of(&store, &ctx), stored), (vec![], None, 0));
}

#[test]
fn an_answer_from_before_a_room_was_replaced_touches_nothing_new() {
	// A room deleted and declared again holds a new message under the same id,
	// edited at the same time. The old refusal is not about it.
	let (_dir, _path, mut store) = open_store();
	store.room_support.reaction_details = true;
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	let (_accepted, edit) = dispatch_edit(&store, &ctx, "old");

	block_on(store.delete_room(&ctx.product_id, ROOM)).unwrap();
	let owner = store.user_action_owner().unwrap();
	create_room(&store, &ctx, ROOM, DETAILS).unwrap();
	assert_eq!(
		block_on(store.register_user_actions(&ctx.product_id, ROOM, owner)),
		Ok(UserActionRegistration::Registered)
	);
	hold_stored(&store, &ctx, "pending");
	block_on(store.edit_user_message(&ctx.product_id, ROOM, "pending", text("new"), Some(10)))
		.unwrap();
	let replacement = (outbox_of(&store, &ctx), messages(&store, &ctx, ROOM));
	settle(&store, &ctx, &edit, rejected());

	assert_eq!((outbox_of(&store, &ctx), messages(&store, &ctx, ROOM)), replacement);
}

#[test]
fn an_answer_for_a_room_declared_again_leaves_its_new_entries_alone() {
	// A room deleted and declared again can reach the same generation and
	// hold a message under the same id. The old answer is not about it.
	let (_dir, _path, store) = open_store();
	let ctx = keep_in_product(&store);
	let entry = enqueue(&store, &ctx, "m1");
	let old = next_of(&store, &ctx).expect("the message waits");

	block_on(store.delete_room(&ctx.product_id, ROOM)).unwrap();
	let emptied = (outbox_of(&store, &ctx), rooms_of(&store, &ACCOUNT));
	keep_in_product(&store);
	hold(&store, &ctx, entry.clone(), None);
	settle(&store, &ctx, &old, taken());

	assert_eq!((emptied, outbox_of(&store, &ctx)), ((vec![], vec![]), vec![entry]));
}

#[test]
fn only_a_send_the_outbox_holds_survives_the_restart() {
	// A send nothing will send again must not wait forever, and one the
	// outbox sends again must not show failed in between.
	let (_dir, path, store) = open_store();
	let ctx = host_room(&store);
	hold_stored(&store, &ctx, "held");
	block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("lost".into()),
		text("text of lost"),
		None,
		None,
	))
	.unwrap();
	block_on(store.close()).unwrap();

	let reopened = open_chat_store(path.to_string_lossy().into_owned()).unwrap();
	use crate::host_internal::chat_store::NativeChatStoreExt;
	let store = reopened.core();
	let _binding = bind_account(&store);

	assert_eq!(
		[status_of(&store, &ctx, "held"), status_of(&store, &ctx, "lost")],
		[ChatMessageStatus::Preparing, ChatMessageStatus::Failed]
	);
}

#[test]
fn a_stored_message_follows_its_entry() {
	// In a room the host stores, the stored message shows what the outbox
	// knows: sent once the product has it, failed when it cannot go, and
	// preparing again when the user sends it once more.
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	hold_stored(&store, &ctx, "m1");
	hold_stored(&store, &ctx, "m2");

	let first = next_of(&store, &ctx).expect("the first message waits");
	settle(&store, &ctx, &first, taken());
	let second = next_of(&store, &ctx).expect("the second message waits");
	settle(&store, &ctx, &second, ChatOutboxStep::GaveUp { reason: "no answer" });
	let after_failure = [status_of(&store, &ctx, "m1"), status_of(&store, &ctx, "m2")];
	let retried = block_on(native(&store).retry_outbox_message(
		ctx.product_id.clone(),
		ROOM.into(),
		"m2".into(),
	));

	assert_eq!(
		(first.route, after_failure, retried, status_of(&store, &ctx, "m2"), next_of(&store, &ctx)),
		(
			ChatOutboxRoute::Send,
			[ChatMessageStatus::Sent, ChatMessageStatus::Failed],
			Ok(true),
			ChatMessageStatus::Preparing,
			Some(second),
		)
	);
}

/// The outbox status of each message of `ROOM`, as the store reads them for
/// the native screens.
fn shown_outbox(store: &SqliteChatStore, ctx: &ProductContext) -> Vec<Option<ChatOutboxStatus>> {
	messages(store, ctx, ROOM).into_iter().map(|message| message.outbox).collect()
}

fn native(store: &SqliteChatStore) -> NativeChatStore {
	NativeChatStore { store: Arc::new(store.clone()), revisions: Mutex::default() }
}

fn owner_session(store: &SqliteChatStore) -> Arc<SessionState> {
	store
		.lock_routes()
		.owner
		.as_ref()
		.map(|owner| owner.session.clone())
		.unwrap_or_default()
}

fn bind_account(store: &SqliteChatStore) -> Arc<ChatOutboxSession> {
	let session = owner_session(store);
	session.set_session(outbox_session(ACCOUNT));
	bind_session(store, session)
}

fn bind_session(store: &SqliteChatStore, session: Arc<SessionState>) -> Arc<ChatOutboxSession> {
	let owner = store.user_action_owner().map(|id| store.for_worker(id));
	owner.as_ref().unwrap_or(store).bind_outbox(session, &Spawner::for_test())
}

#[test]
fn only_one_tap_replaces_stale_text_under_the_current_room_terms() {
	for storage in [ChatRoomStorage::Host, ChatRoomStorage::Product] {
		let (_dir, _path, store) = open_store();
		let ctx = keep_in_product(&store);
		let old = enqueue(&store, &ctx, "draft");
		let native = native(&store);
		let send = || {
			block_on(native.resend_stale_text(
				ctx.product_id.clone(),
				ROOM.into(),
				old.message_id.clone(),
			))
		};
		let binding = bind_account(&store);
		assert_eq!(send(), Ok(false), "a pending message is not stale");
		configure(&store, &ctx, storage);
		assert_eq!(next_of(&store, &ctx), None, "the old binding cannot send");
		if storage == ChatRoomStorage::Host {
			assert_eq!(
				shown_outbox(&store, &ctx),
				vec![Some(ChatOutboxStatus::Failed {
					failure: ChatOutboxFailure::Stale,
					retryable: false,
				})]
			);
		}
		drop(binding);
		assert_eq!(send(), Ok(false), "a detached screen cannot send");
		let _binding = bind_account(&store);
		assert_eq!([send(), send()], [Ok(true), Ok(false)]);
		let entries = outbox_of(&store, &ctx);
		let [entry] = entries.as_slice() else { panic!("only the new message should remain") };
		assert_ne!(entry.message_id, old.message_id);
		assert_eq!(
			(&entry.body, entry.binding.storage, entry.status()),
			(&old.body, storage, Some(ChatOutboxStatus::Sending))
		);
		if storage == ChatRoomStorage::Host {
			assert_eq!(shown_outbox(&store, &ctx), vec![Some(ChatOutboxStatus::Sending)]);
		}
	}
}

#[test]
fn a_stored_message_shows_the_outbox_of_the_signed_in_account_only() {
	// The user must tell a message on its way from one that failed, and see
	// whether sending it again can help. No other account sees it.
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	hold_stored(&store, &ctx, "m1");
	hold_stored(&store, &ctx, "m2");
	let first = next_of(&store, &ctx).expect("the first message waits");
	settle(&store, &ctx, &first, ChatOutboxStep::GaveUp { reason: "no answer" });

	let signed_out = shown_outbox(&store, &ctx);
	let session = owner_session(&store);
	let _binding = bind_session(&store, session.clone());
	session.set_session(outbox_session(OTHER_ACCOUNT));
	let other = shown_outbox(&store, &ctx);
	assert_eq!(
		room(&store, &ctx, ROOM).unwrap().last_message,
		None,
		"a preview cannot reveal another account's draft"
	);
	session.set_session(outbox_session(ACCOUNT));
	let signed_in = shown_outbox(&store, &ctx);

	assert_eq!(
		(signed_out, other, signed_in),
		(
			vec![],
			vec![],
			vec![
				Some(ChatOutboxStatus::Failed {
					failure: ChatOutboxFailure::GaveUp,
					retryable: true,
				}),
				Some(ChatOutboxStatus::Sending),
			],
		)
	);
}

#[test]
fn a_version_two_room_gains_an_empty_outbox_and_keeps_its_history() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("chat.sqlite3");
	{
		let mut conn = Connection::open(&path).unwrap();
		migration::chat_migrations().to_version(&mut conn, 2).unwrap();
		conn.execute(
			"INSERT INTO chat_rooms (product_id, room_id, chat_key, name, created_at, updated_at) VALUES (?1, ?2, 'key', 'Lobby', 1, 1)",
			params![PRODUCT, ROOM],
		)
		.unwrap();
		let ctx = product_ctx(PRODUCT);
		let room = dao::load_room(&conn, &ctx.product_id, ROOM).unwrap().unwrap();
		insert_user_message(&conn, &room, "prior", 1, &text("kept"), ChatMessageStatus::Sent, None)
			.unwrap();
	}
	let store = block_on(SqliteChatStore::open(&path)).unwrap();
	let ctx = product_ctx(PRODUCT);
	assert!(outbox_of(&store, &ctx).is_empty(), "no existing message is queued again");
	let prior = messages(&store, &ctx, ROOM).remove(0);
	assert_eq!(
		(prior.body, prior.status, prior.outbox),
		(text("kept"), ChatMessageStatus::Sent, None)
	);
}

#[test]
fn a_read_waiting_for_a_write_cannot_return_after_same_key_relogin() {
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	hold_stored(&store, &ctx, "pending");
	let login = owner_session(&store);
	block_on(async {
		let guard = store.user_action_order.lock().await;
		let mut read = core::pin::pin!(store.messages(&ctx.product_id, ROOM, None, None));
		assert!(futures::poll!(&mut read).is_pending(), "the read waits for the write");
		login.clear_session();
		login.set_session(outbox_session(ACCOUNT));
		drop(guard);
		assert!(read.await.unwrap().is_empty(), "the first login cannot deliver its result");
	});
	assert_eq!(messages(&store, &ctx, ROOM).len(), 1, "the account still owns the send");
}

#[test]
fn a_signed_out_sender_neither_falls_back_to_the_sink_nor_enqueues_under_a_new_account() {
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let session = owner_session(&store);
	session.set_session(outbox_session(ACCOUNT));
	let _binding = bind_session(&store, session.clone());
	let sender = OutboxSender::capture(&store);
	session.clear_session();
	let sent = block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("pending".into()),
		text("private"),
		None,
		None,
	));
	assert!(
		matches!(sent, Err(ChatStoreError::NotConfigured)),
		"an authenticated route fails closed on sign-out"
	);
	session.set_session(outbox_session(OTHER_ACCOUNT));
	assert_eq!(sender.account(), Err(ChatStoreError::NotConfigured));
	assert!(messages(&store, &ctx, ROOM).is_empty(), "the failed append rolled back");
}

#[test]
fn search_messages_and_previews_hide_foreign_pending_content_even_after_acceptance() {
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let session = owner_session(&store);
	session.set_session(outbox_session(ACCOUNT));
	let _binding = bind_session(&store, session.clone());
	hold_stored(&store, &ctx, "original");
	let search = |query| block_on(store.search_messages(&ctx.product_id, query, 10)).unwrap();
	let assert_hidden = |query| {
		assert_eq!(search(query).len(), 1, "the writer can find the text");
		for account in [None, Some(OTHER_ACCOUNT)] {
			match account {
				None => session.clear_session(),
				Some(key) => session.set_session(outbox_session(key)),
			}
			assert!(search(query).is_empty(), "search must not expose a pending row");
			assert!(messages(&store, &ctx, ROOM).is_empty(), "the message list must hide it too");
			assert_eq!(room(&store, &ctx, ROOM).unwrap().last_message, None);
		}
		session.set_session(outbox_session(ACCOUNT));
	};
	assert_hidden("original");
	let send = next_of(&store, &ctx).unwrap();
	block_on(store.edit_user_message(
		&ctx.product_id,
		ROOM,
		"original",
		text("never sent"),
		Some(4),
	))
	.unwrap();
	block_on(store.edit_user_message(
		&ctx.product_id,
		ROOM,
		"original",
		text("private edit"),
		Some(5),
	))
	.unwrap();
	settle(&store, &ctx, &send, taken());
	assert_eq!(status_of(&store, &ctx, "original"), ChatMessageStatus::Sent);
	assert_hidden("private edit");
	let edit = next_of(&store, &ctx).unwrap();
	settle(&store, &ctx, &edit, taken());
	session.set_session(outbox_session(OTHER_ACCOUNT));
	assert_eq!(search("private edit").len(), 1, "the accepted change is no longer pending");
	assert_eq!(
		search("private edit")[0].revision.as_ref().unwrap().body,
		text("text of original"),
		"the superseded draft is not the accepted revision"
	);
}

#[test]
fn repeated_denials_restore_the_body_revision_and_reaction_without_failing_the_send() {
	use crate::host_logic::chat_rooms::{self, CHAT_OUTBOX_REFUSAL_LIMIT, ChatOutboxAttempt};
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	hold_stored(&store, &ctx, "pending");
	let send = next_of(&store, &ctx).unwrap();
	let mut expected = messages(&store, &ctx, ROOM);
	expected[0].status = ChatMessageStatus::Sent;
	expected[0].outbox = None;
	block_on(store.edit_user_message(&ctx.product_id, ROOM, "pending", text("denied"), Some(5)))
		.unwrap();
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "pending", "👍")).unwrap();
	settle(&store, &ctx, &send, taken());
	for _ in 0..2 {
		for count in 0..CHAT_OUTBOX_REFUSAL_LIMIT {
			let change = next_of(&store, &ctx).unwrap();
			assert_eq!(change.refusals, count);
			let denied = ChatOutboxAttempt::Answered(Box::new(Err(truapi::CallError::Denied)));
			let step = chat_rooms::chat_outbox_step(
				&change.action,
				change.binding.storage,
				change.refusals,
				denied,
			);
			settle(&store, &ctx, &change, step);
		}
	}
	assert_eq!(messages(&store, &ctx, ROOM), expected);
	assert_eq!(next_of(&store, &ctx), None);
}

#[test]
fn a_read_receipt_settles_the_pending_send_but_keeps_its_unsent_changes() {
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	hold_stored(&store, &ctx, "pending");
	let sent = next_of(&store, &ctx).unwrap();
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "pending", "👍")).unwrap();
	let receipt = ChatFeedUpdate::StatusChanged {
		message_id: "pending".into(),
		status: ChatMessageStatus::Read,
	};
	assert_eq!(update(&store, &ctx, ROOM, receipt), Ok(ChatFeedOutcome::Applied));
	settle(&store, &ctx, &sent, ChatOutboxStep::GaveUp { reason: "late answer" });
	let change = next_of(&store, &ctx).unwrap();
	assert_eq!(
		change.action,
		ChatUserAction::ReactionPlaced { message_id: "pending".into(), emoji: "👍".into() }
	);
	settle(&store, &ctx, &change, taken());
	assert_eq!(
		(status_of(&store, &ctx, "pending"), next_of(&store, &ctx)),
		(ChatMessageStatus::Read, None)
	);
}

#[test]
fn a_refused_pending_edit_restores_the_last_accepted_body_mark_and_revision() {
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	hold_stored(&store, &ctx, "pending");
	let send = next_of(&store, &ctx).unwrap();
	let edit = |body, time| {
		block_on(store.edit_user_message(&ctx.product_id, ROOM, "pending", text(body), Some(time)))
			.unwrap()
	};
	edit("accepted", 10);
	settle(&store, &ctx, &send, taken());
	let first = next_of(&store, &ctx).unwrap();
	let before = messages(&store, &ctx, ROOM);
	edit("superseded", 20);
	edit("refused", 30);
	settle(&store, &ctx, &first, taken());
	let second = next_of(&store, &ctx).unwrap();
	settle(
		&store,
		&ctx,
		&second,
		ChatOutboxStep::Refused { reason: "not allowed", product_reason: None },
	);
	assert_eq!(messages(&store, &ctx, ROOM), before);
}

#[test]
fn losing_the_worker_during_registration_keeps_the_previous_send_route() {
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let owner = store.user_action_owner().unwrap();
	let disconnect = || {
		let attempt = store.register_worker(
			&ctx.product_id,
			ROOM,
			store.product_declaration(&ctx.product_id, ROOM),
			owner,
			RegisteringWorker { connection: Some(8), connected: || false, registered: || {} },
		);
		assert_eq!(block_on(attempt), Ok(UserActionRegistration::NotOwner));
	};
	let send = || {
		block_on(store.append_user_message(&ctx.product_id, ROOM, None, text("mine"), None, None))
			.unwrap()
			.route
	};
	disconnect();
	assert_eq!(send(), NativeChatSendRoute::UserAction);
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	disconnect();
	assert_eq!(send(), NativeChatSendRoute::MessagePosted);
}

#[test]
fn a_failed_registration_rollback_does_not_enable_dispatch() {
	use std::sync::atomic::{AtomicBool, Ordering};

	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let owner = store.user_action_owner().unwrap();
	let _binding = bind_account(&store);
	hold_stored(&store, &ctx, "pending");
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	block_on(store.write(|conn| {
		conn.execute_batch(
			r#"
			CREATE TRIGGER abort_restore BEFORE UPDATE OF user_actions ON chat_rooms
			WHEN NEW.user_actions = 0
			BEGIN SELECT RAISE(ABORT, 'interrupted rollback'); END;
		"#,
		)?;
		Ok(())
	}))
	.unwrap();
	let connected = AtomicBool::new(true);
	let result = block_on(store.register_worker(
		&ctx.product_id,
		ROOM,
		store.product_declaration(&ctx.product_id, ROOM),
		owner,
		RegisteringWorker {
			connection: Some(8),
			connected: move || connected.swap(false, Ordering::SeqCst),
			registered: || panic!("the registration failed"),
		},
	));
	assert!(matches!(result, Err(ChatStoreError::Database { .. })), "rollback failed");
	assert_eq!(next_of(&store, &ctx).unwrap().route, ChatOutboxRoute::AwaitRegistration);
	let sent =
		block_on(store.append_user_message(&ctx.product_id, ROOM, None, text("local"), None, None))
			.unwrap();
	assert_eq!(sent.route, NativeChatSendRoute::MessagePosted);
}

#[test]
fn a_rolled_back_recovery_cannot_turn_an_unsent_edit_into_a_lost_answer() {
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	hold_stored(&store, &ctx, "pending");
	let send = next_of(&store, &ctx).unwrap();
	block_on(store.edit_user_message(&ctx.product_id, ROOM, "pending", text("changed"), Some(10)))
		.unwrap();
	settle(&store, &ctx, &send, taken());
	let edit = next_of(&store, &ctx).unwrap();
	let room = ChatOutboxRoom { product_id: ctx.product_id.clone(), room_id: ROOM.into() };
	let session = owner_session(&store).lifetime().unwrap();
	let disconnected = block_on(store.start_outbox_action(&room, &edit, &session, |_, _, _| None));
	assert!(matches!(disconnected, Ok(OutboxDispatch::NoWorker)), "the call never started");
	block_on(store.write(|conn| {
		conn.execute_batch(
			r#"
			CREATE TABLE recovery_fault (enabled INTEGER NOT NULL);
			INSERT INTO recovery_fault VALUES (1);
			CREATE TRIGGER abort_recovery BEFORE UPDATE OF in_flight ON chat_outbox
			WHEN OLD.in_flight IS NOT NULL AND NEW.in_flight IS NULL
				AND (SELECT enabled FROM recovery_fault) = 1
			BEGIN SELECT RAISE(ABORT, 'interrupted recovery'); END;
		"#,
		)?;
		Ok(())
	}))
	.unwrap();
	assert!(
		matches!(
			block_on(store.outbox_next(&ACCOUNT, &ctx.product_id, ROOM)),
			Err(ChatStoreError::Database { .. })
		),
		"the failed recovery must report a database error"
	);
	block_on(store.write(|conn| {
		conn.execute("UPDATE recovery_fault SET enabled = 0", [])?;
		Ok(())
	}))
	.unwrap();
	assert_eq!(next_of(&store, &ctx), Some(edit));
}

#[test]
fn a_stale_selection_cannot_start_after_relogin_or_a_room_change() {
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	hold_stored(&store, &ctx, "pending");
	let send = next_of(&store, &ctx).unwrap();
	let room = ChatOutboxRoom { product_id: ctx.product_id.clone(), room_id: ROOM.into() };
	let login = owner_session(&store);
	let session = login.lifetime().unwrap();
	let refused = |token: &CancellationToken| {
		let result = block_on(store.start_outbox_action(&room, &send, token, |_, _, _| {
			panic!("an expired selection must not reach the Worker")
		}));
		assert!(matches!(result, Ok(OutboxDispatch::Changed)), "the sender must re-read");
	};
	login.clear_session();
	login.set_session(outbox_session(ACCOUNT));
	refused(&session);
	let session = login.lifetime().unwrap();
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	refused(&session);
	configure(&store, &ctx, ChatRoomStorage::Product);
	refused(&session);
}

#[test]
fn an_edit_dispatched_before_a_crash_does_not_go_again_on_reopen() {
	let (_dir, path, store) = open_store();
	let ctx = host_room(&store);
	let binding = bind_account(&store);
	hold_stored(&store, &ctx, "pending");
	let send = next_of(&store, &ctx).unwrap();
	block_on(store.edit_user_message(&ctx.product_id, ROOM, "pending", text("changed"), Some(10)))
		.unwrap();
	settle(&store, &ctx, &send, taken());
	let edit = next_of(&store, &ctx).unwrap();
	let room = ChatOutboxRoom { product_id: ctx.product_id.clone(), room_id: ROOM.into() };
	let session = owner_session(&store).lifetime().unwrap();
	let disconnected = block_on(store.start_outbox_action(&room, &edit, &session, |_, _, _| None));
	assert!(
		matches!(disconnected, Ok(OutboxDispatch::NoWorker)),
		"a disconnect after the claim but before dispatch leaves the edit unsent"
	);
	drop(binding);
	let binding = bind_account(&store);
	assert_eq!(
		next_of(&store, &ctx),
		Some(edit.clone()),
		"a cancelled pre-dispatch claim is still unsent"
	);
	let session = owner_session(&store).lifetime().unwrap();
	let order = store.user_action_order.clone();
	let (started, mut first_poll) = futures::channel::oneshot::channel();
	let dispatch = block_on(store.start_outbox_action(&room, &edit, &session, |_, request, _| {
		Some(Box::pin(async move {
			assert!(order.try_lock().is_none(), "registration cannot overtake this poll");
			started.send(request.action).unwrap();
			core::future::pending().await
		}))
	}))
	.unwrap();
	assert_eq!(first_poll.try_recv().unwrap(), Some(edit.action));
	assert!(store.user_action_order.try_lock().is_some(), "an answer cannot block writes");
	let OutboxDispatch::Started(answer) = dispatch else { panic!("the call must have started") };
	drop(answer);
	drop(binding);
	block_on(store.close()).unwrap();
	let reopened = block_on(SqliteChatStore::open(&path)).unwrap();
	assert_eq!(next_of(&reopened, &ctx), None);
	assert_eq!(messages(&reopened, &ctx, ROOM)[0].body, text("changed"));
}

#[test]
fn a_receipt_prevents_a_late_tap_from_sending_the_same_text_again() {
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	let _binding = bind_account(&store);
	hold_stored(&store, &ctx, "m1");
	configure(&store, &ctx, ChatRoomStorage::Host);
	assert_eq!(next_of(&store, &ctx), None);
	block_on(store.write(|conn| {
		conn.execute(
			"UPDATE chat_messages SET status = ?1 WHERE stored_id = 'm1'",
			params![dao::status_code(ChatMessageStatus::Read)],
		)?;
		Ok(())
	}))
	.unwrap();
	let sent = block_on(native(&store).resend_stale_text(
		ctx.product_id.clone(),
		ROOM.into(),
		"m1".into(),
	));
	assert_eq!((sent, shown_outbox(&store, &ctx)), (Ok(false), vec![None]));
}

#[test]
fn a_discarded_message_leaves_the_room_unless_the_other_side_has_it() {
	// A message the user gave up must not stay in the room as a failure no
	// one can act on. One a receipt showed the other side has stays.
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	hold_stored(&store, &ctx, "m1");
	hold_stored(&store, &ctx, "m2");
	while let Some(next) = next_of(&store, &ctx) {
		settle(&store, &ctx, &next, ChatOutboxStep::GaveUp { reason: "no answer" });
	}
	block_on(store.write(|conn| {
		conn.execute(
			"UPDATE chat_messages SET status = ?1 WHERE stored_id = 'm2'",
			params![dao::status_code(ChatMessageStatus::Delivered)],
		)?;
		Ok(())
	}))
	.expect("a receipt moves the message on");
	let native = native(&store);
	let discard = |id: &str| {
		block_on(native.discard_outbox_message(ctx.product_id.clone(), ROOM.into(), id.into()))
	};

	let signed_out = discard("m1");
	let _binding = bind_account(&store);
	let discarded = [discard("m1"), discard("m2")];
	let left: Vec<String> = messages(&store, &ctx, ROOM)
		.into_iter()
		.map(|message| message.message_id)
		.collect();

	assert_eq!(
		(signed_out, discarded, left, outbox_of(&store, &ctx)),
		(Ok(false), [Ok(true), Ok(true)], vec!["m2".to_owned()], vec![])
	);
}

#[test]
fn only_the_signed_in_account_retries_its_messages() {
	let (_dir, _path, store) = open_store();
	let ctx = host_room(&store);
	hold_stored(&store, &ctx, "m1");
	let first = next_of(&store, &ctx).expect("the message waits");
	settle(&store, &ctx, &first, ChatOutboxStep::GaveUp { reason: "no answer" });
	let native = native(&store);
	let retry =
		|| block_on(native.retry_outbox_message(ctx.product_id.clone(), ROOM.into(), "m1".into()));

	let signed_out = retry();
	let session = owner_session(&store);
	session.set_session(outbox_session(ACCOUNT));
	let previous = bind_session(&store, session);
	let replacement = signed_in();
	replacement.set_session(outbox_session(OTHER_ACCOUNT));
	store.install_user_actions(
		Box::new(|_| None),
		replacement.clone(),
		ProductRoomRoutes::default(),
	);
	let binding = bind_session(&store, replacement.clone());
	assert!(!previous.is_current(), "the first runtime no longer owns the store");
	let other = retry();
	drop(binding);
	let detached = retry();
	replacement.set_session(outbox_session(ACCOUNT));
	let _binding = bind_session(&store, replacement);
	let signed_in = retry();

	assert_eq!(
		(signed_out, other, detached, signed_in, status_of(&store, &ctx, "m1")),
		(Ok(false), Ok(false), Ok(false), Ok(true), ChatMessageStatus::Preparing)
	);
}
