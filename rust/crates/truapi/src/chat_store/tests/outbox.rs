//! The outbox in the chat database: what waits survives a restart, goes in
//! order once for the account that sent it, and leaves no history behind.

use truapi::latest::{ChatMessageStatus, ChatUserAction};

use super::*;
use crate::host_logic::chat_rooms::{
	ChatOutboxEntry, ChatOutboxFailure, ChatOutboxRoute, ChatOutboxState, ChatOutboxStep,
	ProductReason,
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
	let config = ChatRoomConfig { product_source: true, reaction_details: false }.encode();
	let room_key = product_chat_key(&ctx.product_id, ROOM);
	block_on(store.db.write(move |tx| {
		tx.execute(
			"UPDATE chat_rooms SET config = ?1, config_generation = config_generation + 1 WHERE chat_key = ?2",
			params![config, room_key],
		)?;
		Ok(())
	}))
	.unwrap();
	ctx
}

/// A room of `PRODUCT` the host stores, registered for user actions, in a
/// store that hands its other user actions nowhere.
fn host_room(store: &SqliteChatStore) -> ProductContext {
	let ctx = product_ctx(PRODUCT);
	assert!(store.install_user_actions(Box::new(|_| {})), "a fresh store takes a sink");
	create_room(store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	assert_eq!(block_on(store.register_user_actions(&ctx.product_id, ROOM)), Ok(true));
	ctx
}

fn enqueue_as(
	store: &SqliteChatStore,
	account: &[u8; 32],
	ctx: &ProductContext,
	id: &str,
) -> ChatOutboxEntry {
	block_on(store.enqueue_product_message(
		account,
		&ctx.product_id,
		ROOM,
		Some(id.into()),
		text(&format!("text of {id}")),
		None,
		Some(1_700_000_000_000),
	))
	.expect("the message waits in the outbox")
}

fn enqueue(store: &SqliteChatStore, ctx: &ProductContext, id: &str) -> ChatOutboxEntry {
	enqueue_as(store, &ACCOUNT, ctx, id)
}

/// Keep `id`, a message of the user the room stores, in its outbox.
fn hold_stored(store: &SqliteChatStore, ctx: &ProductContext, id: &str) {
	block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some(id.into()),
		text(&format!("text of {id}")),
		None,
		Some(1_700_000_000_000),
	))
	.expect("the user message is stored");
	let chat_key = product_chat_key(&ctx.product_id, ROOM);
	let entry =
		ChatOutboxEntry::new(id.into(), 1_700_000_000_000, text(&format!("text of {id}")), None);
	let stored_id = id.to_owned();
	block_on(store.write(move |conn| {
		let message = acted_message(conn, stored_id)?;
		crate::chat_store::outbox::insert_entry(conn, &ACCOUNT, &chat_key, &entry, Some(&message))
	}))
	.expect("the outbox holds the stored message");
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
	block_on(store.settle_outbox_action(&ctx.product_id, ROOM, sent.clone(), step))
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

fn new_message(id: &str) -> ChatUserAction {
	ChatUserAction::NewMessage {
		body: text(&format!("text of {id}")),
		reply_to: None,
		message_id: Some(id.into()),
		timestamp: Some(1_700_000_000_000),
	}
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
				vec![entry],
				vec![ChatOutboxRoom { product_id: ctx.product_id.clone(), room_id: ROOM.into() }],
			),
			new_message("m1"),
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
	enqueue_as(&store, &OTHER_ACCOUNT, &ctx, "theirs");
	enqueue(&store, &ctx, "mine");

	let edited = block_on(store.edit_outbox_message(
		&ACCOUNT,
		&ctx.product_id,
		ROOM,
		"theirs",
		text("x"),
		5,
	));
	let shown: Vec<String> =
		outbox_of(&store, &ctx).into_iter().map(|entry| entry.message_id).collect();
	let sent = send_all(&store, &ctx);

	assert_eq!(
		(edited, shown, sent, rooms_of(&store, &ACCOUNT), rooms_of(&store, &OTHER_ACCOUNT).len()),
		(Ok(false), vec!["mine".to_owned()], vec![new_message("mine")], vec![], 1)
	);
}

#[test]
fn changes_on_a_waiting_message_survive_a_restart_and_go_after_it() {
	let (_dir, path, store) = open_store();
	let ctx = keep_in_product(&store);
	enqueue(&store, &ctx, "m1");
	let id = &ctx.product_id;
	let held = [
		block_on(store.edit_outbox_message(&ACCOUNT, id, ROOM, "m1", text("edited"), 5)),
		block_on(store.place_outbox_reaction(&ACCOUNT, id, ROOM, "m1", "👍")),
		block_on(store.place_outbox_reaction(&ACCOUNT, id, ROOM, "m1", "🔥")),
		block_on(store.remove_outbox_reaction(&ACCOUNT, id, ROOM, "m1", "🔥")),
		block_on(store.edit_outbox_message(&ACCOUNT, id, ROOM, "elsewhere", text("x"), 5)),
	];
	block_on(store.close()).unwrap();
	let store = block_on(SqliteChatStore::open(&path)).unwrap();

	let sent = send_all(&store, &ctx);

	assert_eq!(
		(held, sent, outbox_of(&store, &ctx)),
		(
			[Ok(true), Ok(true), Ok(true), Ok(true), Ok(false)],
			vec![
				new_message("m1"),
				ChatUserAction::EditMessage { message_id: "m1".into(), body: text("edited") },
				ChatUserAction::ReactionPlaced { message_id: "m1".into(), emoji: "👍".into() },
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
	enqueue(&store, &ctx, "m1");
	let first = next_of(&store, &ctx).expect("the message waits");
	block_on(store.place_outbox_reaction(&ACCOUNT, &ctx.product_id, ROOM, "m1", "👍")).unwrap();
	settle(&store, &ctx, &first, taken());
	block_on(store.remove_outbox_reaction(&ACCOUNT, &ctx.product_id, ROOM, "m1", "👍")).unwrap();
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
	enqueue(&store, &ctx, "m1");
	enqueue(&store, &ctx, "m2");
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

	let second = next_of(&store, &ctx).map(|next| next.action);
	let retried = block_on(store.retry_outbox_message(&ACCOUNT, &ctx.product_id, ROOM, "m1"));
	let states: Vec<(String, ChatOutboxState)> = outbox_of(&store, &ctx)
		.into_iter()
		.map(|entry| (entry.message_id, entry.state))
		.collect();
	let discarded = block_on(store.discard_outbox_message(&ACCOUNT, &ctx.product_id, ROOM, "m1"));
	let on_its_way = block_on(store.discard_outbox_message(&ACCOUNT, &ctx.product_id, ROOM, "m2"));

	assert_eq!(
		(second, retried, states, discarded, on_its_way, open.try_recv().ok()),
		(
			Some(new_message("m2")),
			Ok(false),
			vec![
				(
					"m1".into(),
					ChatOutboxState::Failed(ChatOutboxFailure::Refused {
						product_reason: ProductReason::new("too long"),
					}),
				),
				("m2".into(), ChatOutboxState::Sending),
			],
			Ok(true),
			Ok(false),
			Some(NativeChatRefusal {
				message_id: "m1".into(),
				action: NativeChatRefusedAction::Message,
				reason: Some("too long".into()),
			}),
		)
	);
}

#[test]
fn an_answer_after_the_room_changed_its_configuration_changes_nothing() {
	// A late answer was given on the room's old terms. The message goes again
	// on the new ones, under the same id, so the product keeps it once.
	let (_dir, _path, store) = open_store();
	let ctx = keep_in_product(&store);
	enqueue(&store, &ctx, "m1");
	let before = next_of(&store, &ctx).expect("the message waits");
	let room_key = product_chat_key(&ctx.product_id, ROOM);
	block_on(store.db.write(move |tx| {
		tx.execute(
			"UPDATE chat_rooms SET config_generation = config_generation + 1 WHERE chat_key = ?1",
			params![room_key],
		)?;
		Ok(())
	}))
	.unwrap();

	settle(&store, &ctx, &before, taken());
	let after = next_of(&store, &ctx).expect("the message still waits");

	assert_eq!(
		(after.action, after.seq, after.generation),
		(before.action, before.seq, before.generation + 1)
	);
}

#[test]
fn an_answer_for_a_room_declared_again_leaves_its_new_entries_alone() {
	// A room deleted and declared again can reach the same generation and
	// hold a message under the same id. The old answer is not about it.
	let (_dir, _path, store) = open_store();
	let ctx = keep_in_product(&store);
	enqueue(&store, &ctx, "m1");
	let old = next_of(&store, &ctx).expect("the message waits");

	block_on(store.delete_room(&ctx.product_id, ROOM)).unwrap();
	let emptied = (outbox_of(&store, &ctx), rooms_of(&store, &ACCOUNT));
	keep_in_product(&store);
	let entry = enqueue(&store, &ctx, "m1");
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
	let store = reopened.core();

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
	hold_stored(&store, &ctx, "m1");
	hold_stored(&store, &ctx, "m2");

	let first = next_of(&store, &ctx).expect("the first message waits");
	settle(&store, &ctx, &first, taken());
	let second = next_of(&store, &ctx).expect("the second message waits");
	settle(&store, &ctx, &second, ChatOutboxStep::GaveUp { reason: "no answer" });
	let after_failure = [status_of(&store, &ctx, "m1"), status_of(&store, &ctx, "m2")];
	let retried = block_on(store.retry_outbox_message(&ACCOUNT, &ctx.product_id, ROOM, "m2"));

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
