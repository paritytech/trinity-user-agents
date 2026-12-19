//! A room registered for user actions: one route for each change of the user,
//! the verdict on each action, and what peers report back.

use std::{sync, time::Duration};

use futures::{
	channel::{mpsc::UnboundedReceiver, oneshot},
	future,
};
use truapi::latest::{ChatContactEvent, ChatMessageStatus, ChatUserAction};

use super::*;
use crate::host_logic::chat_rooms::{ChatUserActionVerdict, ProductReason};

const PRODUCT: &str = "actions.dot";

/// A store that hands its user actions to the receiver, with a room of
/// `PRODUCT` registered for them.
fn registered_room()
-> (tempfile::TempDir, SqliteChatStore, ProductContext, UnboundedReceiver<PendingChatUserAction>) {
	let (dir, _path, store) = open_store();
	let (sender, actions) = mpsc::unbounded();
	let owner = store.install_user_actions(sink(sender), signed_in(), ProductRoomRoutes::default());
	let ctx = product_ctx(PRODUCT);
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	assert_eq!(
		block_on(store.register_worker(
			&ctx.product_id,
			ROOM,
			store.product_declaration(&ctx.product_id, ROOM),
			owner,
			RegisteringWorker { connection: Some(1), connected: || true, registered: || {} },
		)),
		Ok(REGISTERED)
	);
	(dir, store, ctx, actions)
}

/// A sink that hands each action to `sender`.
fn sink(sender: mpsc::UnboundedSender<PendingChatUserAction>) -> UserActionSink {
	Box::new(move |action| {
		sender.unbounded_send(action).expect("the test keeps the receiver");
		None
	})
}

const REGISTERED: UserActionRegistration = UserActionRegistration::Registered;

/// Register `room_id` under the store's current owner.
fn register(
	store: &SqliteChatStore,
	ctx: &ProductContext,
	room_id: &str,
) -> UserActionRegistration {
	let owner = store.user_action_owner().expect("the store has an owner");
	block_on(store.register_user_actions(&ctx.product_id, room_id, owner)).unwrap()
}

fn send(store: &SqliteChatStore, ctx: &ProductContext, id: &str) -> NativeChatSentMessage {
	block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some(id.into()),
		ChatMessageBody::Text { text: format!("text of {id}") },
		None,
		Some(1_700_000_000_000),
	))
	.expect("the user message is stored")
}

/// The actions handed over so far, without waiting for more.
fn handed(actions: &mut UnboundedReceiver<PendingChatUserAction>) -> Vec<PendingChatUserAction> {
	let mut handed = Vec::new();
	while let Ok(action) = actions.try_recv() {
		handed.push(action);
	}
	handed
}

fn handed_actions(actions: &mut UnboundedReceiver<PendingChatUserAction>) -> Vec<ChatUserAction> {
	handed(actions).into_iter().map(|pending| pending.request.action).collect()
}

fn status_of(store: &SqliteChatStore, ctx: &ProductContext, id: &str) -> ChatMessageStatus {
	messages(store, ctx, ROOM)
		.into_iter()
		.find(|message| message.message_id == id)
		.expect("the message is stored")
		.status
}

fn refused() -> ChatUserActionVerdict {
	ChatUserActionVerdict::Refused { reason: "no", product_reason: None }
}

#[test]
fn each_message_of_the_user_takes_exactly_one_route() {
	// The legacy bot path and the user-action path must never both carry one
	// message, and a room only takes the new path while its latest declaration
	// registered for it.
	let (_dir, store, ctx, mut actions) = registered_room();

	let sent = send(&store, &ctx, "m1");
	assert_eq!(
		(sent.route, sent.message.status),
		(NativeChatSendRoute::UserAction, ChatMessageStatus::Preparing)
	);
	assert_eq!(
		handed_actions(&mut actions),
		[ChatUserAction::NewMessage {
			body: ChatMessageBody::Text { text: "text of m1".into() },
			reply_to: None,
			message_id: Some("m1".into()),
			timestamp: Some(1_700_000_000_000),
		}]
	);

	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	let sent = send(&store, &ctx, "m2");
	assert_eq!(
		(sent.route, sent.message.status),
		(NativeChatSendRoute::MessagePosted, ChatMessageStatus::Sent)
	);
	assert_eq!(handed_actions(&mut actions), []);
}

#[test]
fn a_store_the_core_does_not_send_from_keeps_the_message_posted_route() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx(PRODUCT);
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	assert_eq!(
		block_on(store.register_user_actions(&ctx.product_id, ROOM, 7)),
		Ok(UserActionRegistration::NotOwner),
		"a store no runtime owns registers nothing"
	);

	let sent = send(&store, &ctx, "m1");

	assert_eq!(
		(sent.route, sent.message.status),
		(NativeChatSendRoute::MessagePosted, ChatMessageStatus::Sent)
	);
}

#[test]
fn a_quote_names_the_products_id_of_the_message() {
	let (_dir, store, ctx, mut actions) = registered_room();
	update(&store, &ctx, ROOM, new_message("p1", "contact", "hello")).unwrap();

	block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("m1".into()),
		ChatMessageBody::Text { text: "hi back".into() },
		Some(stored_id(&ctx, ROOM, "p1")),
		Some(5),
	))
	.unwrap();
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();

	let handed = handed(&mut actions);
	let ChatUserAction::NewMessage { reply_to, .. } = &handed[0].request.action else {
		panic!("the send comes first: {handed:?}");
	};
	assert_eq!(reply_to.as_deref(), Some("p1"), "the product knows the quote by its own id");
	assert_eq!(handed[1].request.room_id, ROOM);
}

#[test]
fn the_verdict_on_a_send_sets_its_status_and_an_unknown_one_fails_until_a_receipt() {
	// A lost answer must not leave the message `Preparing` for good, and
	// must not hide a later receipt proving that the message arrived.
	let (_dir, store, ctx, mut actions) = registered_room();
	for id in ["taken", "refused", "unknown"] {
		send(&store, &ctx, id);
	}
	let verdicts = [
		ChatUserActionVerdict::Accepted,
		refused(),
		ChatUserActionVerdict::Unknown { reason: "lost" },
	];

	for (action, verdict) in handed(&mut actions).into_iter().zip(verdicts) {
		block_on(store.settle_user_action(action, verdict)).unwrap();
	}

	assert_eq!(
		["taken", "refused", "unknown"].map(|id| status_of(&store, &ctx, id)),
		[ChatMessageStatus::Sent, ChatMessageStatus::Failed, ChatMessageStatus::Failed]
	);

	let delivered = ChatFeedUpdate::StatusChanged {
		message_id: "unknown".into(),
		status: ChatMessageStatus::Delivered,
	};
	update(&store, &ctx, ROOM, delivered).unwrap();
	assert_eq!(status_of(&store, &ctx, "unknown"), ChatMessageStatus::Delivered);
}

#[test]
fn a_late_verdict_leaves_a_message_the_room_keeps_again_under_its_id() {
	// The product deletes and declares the room again while its answers are
	// on their way. Its messages and the user's next send reuse their ids, and
	// a refusal of what the user did in the old room must not touch them.
	let (_dir, store, ctx, mut actions) = registered_room();
	update(&store, &ctx, ROOM, new_message("p1", "contact", "hello")).unwrap();
	send(&store, &ctx, "m1");
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	let late = handed(&mut actions);

	assert_eq!(block_on(store.delete_room(&ctx.product_id, ROOM)), Ok(true));
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	assert_eq!(register(&store, &ctx, ROOM), REGISTERED);
	update(&store, &ctx, ROOM, new_message("p1", "contact", "hello again")).unwrap();
	send(&store, &ctx, "m1");
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	assert_eq!(handed(&mut actions).len(), 2, "the new room sends its own actions");

	let mut refusals = store.subscribe_refusals(&ctx.product_id, ROOM);
	for action in late {
		block_on(store.settle_user_action(action, refused())).unwrap();
	}
	assert!(refusals.try_recv().is_err(), "a stale refusal is not news for the user");

	let reacted = messages(&store, &ctx, ROOM)
		.iter()
		.find(|message| message.message_id == "p1")
		.is_some_and(|message| message.reactions.iter().any(|summary| summary.reacted_by_user));
	assert_eq!((status_of(&store, &ctx, "m1"), reacted), (ChatMessageStatus::Preparing, true));
}

#[test]
fn a_send_the_app_stopped_during_fails_when_the_app_opens_the_store_again() {
	use crate::host_internal::chat_store::NativeChatStoreExt;

	let (dir, path, store) = open_store();
	let (sender, _actions) = mpsc::unbounded();
	store.install_user_actions(sink(sender), signed_in(), ProductRoomRoutes::default());
	let ctx = product_ctx(PRODUCT);
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	assert_eq!(register(&store, &ctx, ROOM), REGISTERED);
	update(&store, &ctx, ROOM, new_message("p1", "contact", "hello")).unwrap();
	send(&store, &ctx, "m1");
	block_on(store.close()).unwrap();

	let reopened = open_chat_store(path.to_string_lossy().into_owned()).unwrap();

	let store = reopened.core();
	assert_eq!(
		[status_of(&store, &ctx, "m1"), status_of(&store, &ctx, "p1")],
		[ChatMessageStatus::Failed, ChatMessageStatus::Sent],
		"only the user's interrupted send changes"
	);
	drop(dir);
}

#[test]
fn refused_edits_return_to_the_last_body_the_product_took() {
	// Both edits are refused: the product never took "second", so undoing
	// "third" must not bring it back.
	let (_dir, store, ctx, mut actions) = registered_room();
	send(&store, &ctx, "m1");
	let edit = |text: &str, at: u64| {
		block_on(store.edit_user_message(
			&ctx.product_id,
			ROOM,
			"m1",
			ChatMessageBody::Text { text: text.into() },
			Some(at),
		))
		.unwrap();
	};
	edit("second", 10);
	edit("third", 10);
	let [_send, older, newer] = <[PendingChatUserAction; 3]>::try_from(handed(&mut actions))
		.expect("one send and two edits");

	block_on(store.settle_user_action(older, refused())).unwrap();
	assert_eq!(
		messages(&store, &ctx, ROOM)[0].body,
		ChatMessageBody::Text { text: "third".into() }
	);
	block_on(store.settle_user_action(newer, refused())).unwrap();
	let shown = &messages(&store, &ctx, ROOM)[0];
	assert_eq!(
		(&shown.body, shown.edited_at, &shown.revision),
		(&ChatMessageBody::Text { text: "text of m1".into() }, None, &None)
	);
}

#[test]
fn a_new_owner_sees_only_settled_rows_in_history_search_and_room_previews() {
	let (_dir, store, ctx, mut actions) = registered_room();
	for id in ["visible", "first", "second"] {
		send(&store, &ctx, id);
	}
	for action in handed(&mut actions) {
		block_on(store.settle_user_action(action, ChatUserActionVerdict::Accepted)).unwrap();
	}
	for id in ["first", "second"] {
		block_on(store.edit_user_message(
			&ctx.product_id,
			ROOM,
			id,
			ChatMessageBody::Text { text: "private draft".into() },
			Some(10),
		))
		.unwrap();
	}
	let edits = handed(&mut actions);
	assert_eq!(edits.len(), 2);
	let assert_visible = |count, drafts, last: &str| {
		let history = messages(&store, &ctx, ROOM);
		let found = block_on(store.search_messages(&ctx.product_id, "private", 10)).unwrap();
		let preview = room(&store, &ctx, ROOM).unwrap().last_message.unwrap();
		let rooms = block_on(store.list_rooms(&ctx.product_id)).unwrap();
		assert_eq!(
			(history.len(), found.len(), preview.message_id.as_str()),
			(count, drafts, last)
		);
		assert_eq!(rooms[0].last_message.as_ref(), Some(&preview));
	};
	assert_visible(3, 2, "second");
	store.install_user_actions(Box::new(Some), signed_in(), ProductRoomRoutes::default());
	assert_visible(1, 0, "visible");
	for edit in edits {
		block_on(store.settle_user_action(edit, refused())).unwrap();
	}
	assert_visible(3, 0, "second");
}

#[test]
fn a_refused_edit_never_stays_as_the_revision_of_an_edit_the_product_took() {
	// The message keeps the body before its current edit as its revision,
	// in its history and in the room preview. An edit the product refused
	// must not stay there, whatever order the verdicts arrive in and even
	// when the edits carry the same time. A revision the product took stays.
	struct Case {
		edits: &'static [(&'static str, u64)],
		verdicts: &'static [(usize, bool)],
		shown: (&'static str, u64, (&'static str, Option<u64>)),
	}
	const ORIGINAL: &str = "text of m1";
	let cases = [
		Case {
			edits: &[("second", 10), ("third", 11)],
			verdicts: &[(0, false), (1, true)],
			shown: ("third", 11, (ORIGINAL, None)),
		},
		Case {
			edits: &[("second", 10), ("third", 10)],
			verdicts: &[(0, false), (1, true)],
			shown: ("third", 10, (ORIGINAL, None)),
		},
		Case {
			edits: &[("second", 10), ("third", 11)],
			verdicts: &[(1, true), (0, false)],
			shown: ("third", 11, (ORIGINAL, None)),
		},
		Case {
			edits: &[("second", 10), ("third", 10)],
			verdicts: &[(1, true), (0, false)],
			shown: ("third", 10, (ORIGINAL, None)),
		},
		Case {
			edits: &[("second", 10), ("third", 11)],
			verdicts: &[(0, true), (1, true)],
			shown: ("third", 11, ("second", Some(10))),
		},
		Case {
			edits: &[("second", 10), ("third", 11), ("fourth", 12)],
			verdicts: &[(0, false), (1, true), (2, false)],
			shown: ("third", 11, (ORIGINAL, None)),
		},
		Case {
			edits: &[("second", 10), ("third", 11), ("fourth", 12)],
			verdicts: &[(0, false), (1, true), (2, true)],
			shown: ("fourth", 12, ("third", Some(11))),
		},
		Case {
			edits: &[("second", 10), ("third", 11), ("fourth", 12)],
			verdicts: &[(0, true), (1, false), (2, true)],
			shown: ("fourth", 12, ("second", Some(10))),
		},
		Case {
			edits: &[("second", 10), ("third", 11), ("fourth", 12)],
			verdicts: &[(2, true), (0, false), (1, false)],
			shown: ("fourth", 12, (ORIGINAL, None)),
		},
		Case {
			edits: &[("same", 10), ("same", 10), ("fourth", 12)],
			verdicts: &[(0, false), (1, true), (2, true)],
			shown: ("fourth", 12, ("same", Some(10))),
		},
		Case {
			edits: &[("second", 10), ("third", 11), ("fourth", 12)],
			verdicts: &[(1, true), (0, false), (2, false)],
			shown: ("third", 11, (ORIGINAL, None)),
		},
		Case {
			edits: &[("same", 10), ("same", 10), ("same", 10)],
			verdicts: &[(0, false), (1, true), (2, true)],
			shown: ("same", 10, ("same", Some(10))),
		},
		Case {
			edits: &[("second", u64::MAX), ("third", 11)],
			verdicts: &[(0, false), (1, true)],
			shown: ("third", 11, (ORIGINAL, None)),
		},
	];
	let text = |text: &str| ChatMessageBody::Text { text: text.into() };
	for (index, case) in cases.iter().enumerate() {
		let (_dir, store, ctx, mut actions) = registered_room();
		send(&store, &ctx, "m1");
		let sent = handed(&mut actions).pop().unwrap();
		block_on(store.settle_user_action(sent, ChatUserActionVerdict::Accepted)).unwrap();
		for &(body, at) in case.edits {
			block_on(store.edit_user_message(&ctx.product_id, ROOM, "m1", text(body), Some(at)))
				.unwrap();
		}
		let mut edits: Vec<_> = handed(&mut actions).into_iter().map(Some).collect();
		for &(edit, accepted) in case.verdicts {
			let verdict = if accepted { ChatUserActionVerdict::Accepted } else { refused() };
			let edit = edits[edit].take().expect("each edit has one verdict");
			block_on(store.settle_user_action(edit, verdict)).unwrap();
		}

		let (body, edited_at, (revision, revision_edited_at)) = case.shown;
		let revision =
			Some(NativeChatRevision { body: text(revision), edited_at: revision_edited_at });
		let shown = &messages(&store, &ctx, ROOM)[0];
		let preview = room(&store, &ctx, ROOM).expect("the room exists").last_revision;
		assert_eq!(
			(&shown.body, shown.edited_at, &shown.revision, &preview),
			(&text(body), Some(edited_at), &revision, &revision),
			"case {index}"
		);
	}
}

#[test]
fn a_refusal_that_fails_to_commit_leaves_the_next_refusal_working() {
	// The runtime logs a verdict it could not write and goes on, so the next
	// verdict must still match what the row shows.
	let (_dir, store, ctx, mut actions) = registered_room();
	send(&store, &ctx, "m1");
	let sent = handed(&mut actions).pop().unwrap();
	block_on(store.settle_user_action(sent, ChatUserActionVerdict::Accepted)).unwrap();
	for (text, at) in [("second", 10), ("third", 11)] {
		let body = ChatMessageBody::Text { text: text.into() };
		block_on(store.edit_user_message(&ctx.product_id, ROOM, "m1", body, Some(at))).unwrap();
	}
	let [older, newer] = <[PendingChatUserAction; 2]>::try_from(handed(&mut actions)).unwrap();

	drop(pause_next_commit(&store));
	assert!(block_on(store.settle_user_action(older, refused())).is_err(), "COMMIT rolls back");
	block_on(store.settle_user_action(newer, refused())).unwrap();

	let shown = &messages(&store, &ctx, ROOM)[0];
	assert_eq!(
		(&shown.body, shown.edited_at, &shown.revision),
		(&ChatMessageBody::Text { text: "text of m1".into() }, None, &None)
	);
}

#[test]
fn a_local_edit_keeps_the_accepted_revision_when_the_previous_owner_refuses() {
	let (_dir, store, ctx, mut actions) = registered_room();
	send(&store, &ctx, "m1");
	let sent = handed(&mut actions).pop().unwrap();
	block_on(store.settle_user_action(sent, ChatUserActionVerdict::Accepted)).unwrap();
	let text = |text: &str| ChatMessageBody::Text { text: text.into() };
	block_on(store.edit_user_message(&ctx.product_id, ROOM, "m1", text("second"), Some(10)))
		.unwrap();
	let pending = handed(&mut actions).pop().unwrap();
	let (sender, mut later) = mpsc::unbounded();
	store.install_user_actions(sink(sender), signed_in(), ProductRoomRoutes::default());
	block_on(store.edit_user_message(&ctx.product_id, ROOM, "m1", text("local"), Some(11)))
		.unwrap();
	let mut refusals = store.subscribe_refusals(&ctx.product_id, ROOM);
	block_on(store.settle_user_action(pending, refused())).unwrap();

	let shown = &messages(&store, &ctx, ROOM)[0];
	let revision = Some(NativeChatRevision { body: text("text of m1"), edited_at: None });
	assert_eq!(
		(&shown.body, shown.edited_at, &shown.revision),
		(&text("local"), Some(11), &revision)
	);
	assert!(handed(&mut later).is_empty(), "a local edit is not dispatched");
	assert!(refusals.try_recv().is_err(), "the visible edit was not refused");
}

#[test]
fn two_owners_refusing_their_edits_keep_the_last_local_body() {
	for (newer_first, expected) in [(false, "text of m1"), (true, "text of m1"), (false, "local")] {
		let (_dir, store, ctx, mut earlier) = registered_room();
		send(&store, &ctx, "m1");
		let edit = |text: &str, at| {
			block_on(store.edit_user_message(
				&ctx.product_id,
				ROOM,
				"m1",
				ChatMessageBody::Text { text: text.into() },
				Some(at),
			))
			.unwrap();
		};
		edit("second", 10);
		let (sender, mut later) = mpsc::unbounded();
		store.install_user_actions(sink(sender), signed_in(), ProductRoomRoutes::default());
		if expected == "local" {
			edit("local", 10);
		}
		assert_eq!(register(&store, &ctx, ROOM), REGISTERED);
		edit("third", 11);
		let mut edits = [handed(&mut earlier).pop().unwrap(), handed(&mut later).pop().unwrap()];
		if newer_first {
			edits.reverse();
		}
		for edit in edits {
			block_on(store.settle_user_action(edit, refused())).unwrap();
		}
		assert_eq!(
			messages(&store, &ctx, ROOM)[0].body,
			ChatMessageBody::Text { text: expected.into() }
		);
	}
}

#[test]
fn an_older_refusal_leaves_the_reaction_the_next_owner_took() {
	let (_dir, store, ctx, mut earlier) = registered_room();
	update(&store, &ctx, ROOM, new_message("p1", "contact", "hello")).unwrap();
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	let previous = handed(&mut earlier).pop().unwrap();
	let (sender, mut later) = mpsc::unbounded();
	store.install_user_actions(sink(sender), signed_in(), ProductRoomRoutes::default());
	assert_eq!(register(&store, &ctx, ROOM), REGISTERED);
	block_on(store.remove_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	for action in handed(&mut later) {
		block_on(store.settle_user_action(action, ChatUserActionVerdict::Accepted)).unwrap();
	}
	block_on(store.settle_user_action(previous, refused())).unwrap();
	assert!(
		messages(&store, &ctx, ROOM)[0]
			.reactions
			.iter()
			.any(|summary| summary.reacted_by_user),
		"the accepted reaction remains visible"
	);
}

#[test]
fn refused_reactions_return_to_the_state_before_them() {
	let (_dir, store, ctx, mut actions) = registered_room();
	update(&store, &ctx, ROOM, new_message("p1", "contact", "hello")).unwrap();
	let reacted = || {
		messages(&store, &ctx, ROOM)[0]
			.reactions
			.iter()
			.any(|summary| summary.reacted_by_user)
	};

	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	let [placed] = <[PendingChatUserAction; 1]>::try_from(handed(&mut actions)).unwrap();
	block_on(store.settle_user_action(placed, refused())).unwrap();
	assert!(!reacted(), "a refused reaction is taken back");

	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	block_on(store.settle_user_action(handed(&mut actions).remove(0), refused())).unwrap();
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	block_on(store.remove_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	let [placed, removed] = <[PendingChatUserAction; 2]>::try_from(handed(&mut actions)).unwrap();
	block_on(store.settle_user_action(placed, refused())).unwrap();
	block_on(store.settle_user_action(removed, refused())).unwrap();
	assert!(!reacted(), "the product took neither, so the reaction stays off");

	block_on(store.remove_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	assert_eq!(handed(&mut actions).len(), 0, "removing what is not there sends nothing");
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	block_on(store.remove_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	let [_placed, removed] = <[PendingChatUserAction; 2]>::try_from(handed(&mut actions)).unwrap();
	block_on(store.settle_user_action(removed, refused())).unwrap();
	assert!(reacted(), "a refused removal places the reaction again");
}

#[test]
fn seen_names_exactly_each_message_of_another_the_user_saw() {
	let (_dir, store, ctx, mut actions) = registered_room();
	for id in ["seen", "neighbour", "later"] {
		update(&store, &ctx, ROOM, new_message(id, "contact", "hello")).unwrap();
	}
	let mut event = message("event", "contact", "");
	event.body = ChatMessageBody::Event(ChatContactEvent::ContactAdded);
	update(&store, &ctx, ROOM, ChatFeedUpdate::New(event)).unwrap();
	send(&store, &ctx, "mine");
	handed(&mut actions);
	let native = NativeChatStore { store: Arc::new(store.clone()), revisions: Mutex::default() };
	let seen = |ids: &[&str]| {
		let ids = ids.iter().map(|id| id.to_string()).collect();
		block_on(native.mark_messages_seen(ctx.product_id.clone(), ROOM.into(), ids, vec![]))
			.unwrap();
	};

	seen(&["seen", "mine", "unknown"]);
	seen(&["seen"]);
	let first = handed_actions(&mut actions);
	block_on(store.mark_room_seen(&ctx.product_id, ROOM, None)).unwrap();

	assert_eq!(
		(first, handed_actions(&mut actions)),
		(
			vec![ChatUserAction::Seen { message_id: "seen".into() }],
			vec![
				ChatUserAction::Seen { message_id: "neighbour".into() },
				ChatUserAction::Seen { message_id: "later".into() },
			]
		)
	);
}

#[test]
fn a_reported_status_never_moves_back() {
	// Receipts travel over separate paths, so a delivery receipt can arrive
	// after the read receipt of the same message.
	let (_dir, store, ctx, mut actions) = registered_room();
	send(&store, &ctx, "m1");
	let status = |status| ChatFeedUpdate::StatusChanged { message_id: "m1".into(), status };

	update(&store, &ctx, ROOM, status(ChatMessageStatus::Read)).unwrap();
	update(&store, &ctx, ROOM, status(ChatMessageStatus::Delivered)).unwrap();
	let [send] = <[PendingChatUserAction; 1]>::try_from(handed(&mut actions)).unwrap();
	block_on(store.settle_user_action(send, ChatUserActionVerdict::Accepted)).unwrap();

	assert_eq!(status_of(&store, &ctx, "m1"), ChatMessageStatus::Read);
}

#[test]
fn a_quote_that_arrives_before_its_message_finds_it_when_it_arrives() {
	let (_dir, store, ctx, _actions) = registered_room();
	update(&store, &ctx, ROOM, new_reply("reply", "about that", "original")).unwrap();
	let quote = |store: &SqliteChatStore| {
		let reply = messages(store, &ctx, ROOM)
			.into_iter()
			.find(|message| message.message_id == "reply")
			.unwrap();
		(reply.reply_to, reply.reply_to_message_id)
	};
	assert_eq!(quote(&store), (None, Some("original".into())));

	update(&store, &ctx, ROOM, new_message("original", "contact", "first")).unwrap();

	assert_eq!(quote(&store), (Some(stored_id(&ctx, ROOM, "original")), Some("original".into())));
}

#[test]
fn a_file_of_the_first_schema_migrates_with_its_rooms_unregistered() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("chat.sqlite3");
	{
		let mut conn = Connection::open(&path).unwrap();
		migration::chat_migrations().to_version(&mut conn, 1).unwrap();
		conn.execute(
			"INSERT INTO chat_rooms (product_id, room_id, chat_key, name, created_at, updated_at) VALUES (?1, ?2, ?3, 'Lobby', 1, 1)",
			params![PRODUCT, ROOM, "key"],
		)
		.unwrap();
	}
	let store = block_on(SqliteChatStore::open(&path)).unwrap();
	let (sender, mut actions) = mpsc::unbounded();
	store.install_user_actions(sink(sender), signed_in(), ProductRoomRoutes::default());
	let ctx = product_ctx(PRODUCT);

	let sent = send(&store, &ctx, "m1");

	assert_eq!(sent.route, NativeChatSendRoute::MessagePosted);
	assert_eq!(handed_actions(&mut actions), []);
}

#[test]
fn the_open_room_hears_each_refusal_with_the_reason_of_the_product_once() {
	// The user reads why the product refused what they did, in the room
	// they have open, and nowhere else. A lost answer is not a refusal.
	let (_dir, store, ctx, mut actions) = registered_room();
	create_room(&store, &ctx, "other", ChatRoomConfig::default()).unwrap();
	update(&store, &ctx, ROOM, new_message("p1", "contact", "hello")).unwrap();
	let mut open = store.subscribe_refusals(&ctx.product_id, ROOM);
	let mut other = store.subscribe_refusals(&ctx.product_id, "other");
	send(&store, &ctx, "m1");
	send(&store, &ctx, "m2");
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();
	let [send_one, send_two, reaction] =
		<[PendingChatUserAction; 3]>::try_from(handed(&mut actions)).unwrap();
	let rejected = |text: &str| ChatUserActionVerdict::Refused {
		reason: "the product rejected the action",
		product_reason: ProductReason::new(text),
	};

	block_on(store.settle_user_action(send_one, rejected("No links, please."))).unwrap();
	block_on(store.settle_user_action(send_two, ChatUserActionVerdict::Unknown { reason: "lost" }))
		.unwrap();
	block_on(store.settle_user_action(reaction, refused())).unwrap();
	let mut late = store.subscribe_refusals(&ctx.product_id, ROOM);

	let mut heard = Vec::new();
	while let Ok(refusal) = open.try_recv() {
		heard.push(refusal);
	}
	assert_eq!(
		heard,
		[
			NativeChatRefusal {
				message_id: "m1".into(),
				action: NativeChatRefusedAction::Message,
				reason: Some("No links, please.".into()),
			},
			NativeChatRefusal {
				message_id: "p1".into(),
				action: NativeChatRefusedAction::Reaction,
				reason: None,
			},
		]
	);
	assert!(other.try_recv().is_err(), "another room hears nothing");
	assert!(late.try_recv().is_err(), "a room opened later does not replay a refusal");
	assert_eq!(
		[status_of(&store, &ctx, "m1"), status_of(&store, &ctx, "m2")],
		[ChatMessageStatus::Failed, ChatMessageStatus::Failed],
		"a lost answer fails the send too, without a refusal"
	);
}

#[test]
fn a_room_routes_only_under_the_owner_that_registered_it() {
	// A runtime that replaces another must not inherit the rooms the other
	// one's Workers registered: those Workers may belong to another session,
	// and the new runtime's Worker has not said it takes them.
	let (_dir, store, ctx, mut earlier) = registered_room();
	let (sender, mut later) = mpsc::unbounded();
	let later_owner =
		store.install_user_actions(sink(sender), signed_in(), ProductRoomRoutes::default());

	let before = send(&store, &ctx, "m1");
	assert_eq!(register(&store, &ctx, ROOM), REGISTERED);
	let after = send(&store, &ctx, "m2");
	store.release_user_actions(later_owner);
	let released = send(&store, &ctx, "m3");

	assert_eq!(
		[before.route, after.route, released.route],
		[
			NativeChatSendRoute::MessagePosted,
			NativeChatSendRoute::UserAction,
			NativeChatSendRoute::MessagePosted
		]
	);
	assert_eq!((handed(&mut earlier).len(), handed(&mut later).len()), (0, 1));
}

const COMMIT_TIMEOUT: Duration = Duration::from_secs(5);

fn pause_next_commit(
	store: &SqliteChatStore,
) -> (sync::mpsc::Receiver<()>, sync::mpsc::Sender<()>) {
	let (arm, armed) = sync::mpsc::channel();
	let (committing, started) = sync::mpsc::channel();
	let (release, proceed) = sync::mpsc::channel();
	block_on(store.write(move |conn| {
		conn.commit_hook(Some(move || {
			armed.try_recv().is_ok() &&
				(committing.send(()).is_err() || proceed.recv_timeout(COMMIT_TIMEOUT).is_err())
		}))?;
		Ok(())
	}))
	.unwrap();
	arm.send(()).unwrap();
	(started, release)
}

#[test]
fn dropping_the_edit_at_commit_still_hands_it_over_with_its_undo() {
	let (_dir, store, ctx, mut actions) = registered_room();
	send(&store, &ctx, "m1");
	let sent = handed(&mut actions).pop().unwrap();
	block_on(store.settle_user_action(sent, ChatUserActionVerdict::Accepted)).unwrap();
	let (started, release) = pause_next_commit(&store);

	block_on(async {
		let mut edit = Box::pin(store.edit_user_message(
			&ctx.product_id,
			ROOM,
			"m1",
			ChatMessageBody::Text { text: "edited".into() },
			Some(10),
		));
		assert!(futures::poll!(&mut edit).is_pending(), "SQLite has not committed yet");
		started.recv_timeout(COMMIT_TIMEOUT).expect("the edit reached COMMIT");
		drop(edit);
		release.send(()).unwrap();
		drop(store.user_action_order.lock().await);
	});

	let [edit] =
		<[PendingChatUserAction; 1]>::try_from(handed(&mut actions)).expect("one committed edit");
	assert!(
		matches!(edit.request.action, ChatUserAction::EditMessage { .. }),
		"the product receives the edit"
	);
	block_on(store.settle_user_action(edit, refused())).unwrap();
	assert_eq!(
		messages(&store, &ctx, ROOM)[0].body,
		ChatMessageBody::Text { text: "text of m1".into() }
	);
}

#[test]
fn an_append_behind_the_first_registration_uses_its_worker_even_if_the_registrar_drops() {
	let (_dir, store, ctx, mut actions) = registered_room();
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	let owner = store.user_action_owner().unwrap();
	let (started, release) = pause_next_commit(&store);
	let (wake, notified) = sync::mpsc::channel();
	block_on(async {
		let mut registration = Box::pin(store.register_worker(
			&ctx.product_id,
			ROOM,
			store.product_declaration(&ctx.product_id, ROOM),
			owner,
			RegisteringWorker {
				connection: Some(9),
				connected: || true,
				registered: move || wake.send(()).unwrap(),
			},
		));
		assert!(futures::poll!(&mut registration).is_pending(), "registration waits for COMMIT");
		started.recv_timeout(COMMIT_TIMEOUT).expect("registration reached COMMIT");
		let mut send = core::pin::pin!(store.append_user_message(
			&ctx.product_id,
			ROOM,
			Some("m1".into()),
			ChatMessageBody::Text { text: "hello".into() },
			None,
			None,
		));
		assert!(futures::poll!(&mut send).is_pending(), "the append waits behind registration");
		drop(registration);
		release.send(()).unwrap();
		assert_eq!(send.await.unwrap().route, NativeChatSendRoute::UserAction);
		notified
			.try_recv()
			.expect("the durable sender wakes even if the registrar dropped");
		let action = handed(&mut actions).pop().unwrap();
		let answer = store.start_user_action(&action, |id| Some(Box::pin(future::ready(id)))).await;
		assert_eq!(answer.expect("the committed registration selects a Worker").await, 9);
	});
}

/// The Worker connection the room's next action goes to, if any.
fn registered_worker(store: &SqliteChatStore, ctx: &ProductContext) -> Option<u64> {
	*store.action_origin(&ctx.product_id, ROOM)?.worker?.borrow()
}

#[test]
fn a_worker_that_disconnects_during_commit_keeps_the_last_registration_or_none() {
	// The Worker can go away while its registration waits for COMMIT, whether
	// or not the caller still waits. It must neither opt in a room nobody
	// registered nor take the room from the Worker that holds it.
	for (unregistered, abandoned) in [(false, false), (false, true), (true, false), (true, true)] {
		let (_dir, store, ctx, mut actions) = registered_room();
		if unregistered {
			create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
		}
		let owner = store.user_action_owner().unwrap();
		let link = CancellationToken::default();
		let linked = link.clone();
		let (started, release) = pause_next_commit(&store);
		block_on(async {
			let mut registration = Box::pin(store.register_worker(
				&ctx.product_id,
				ROOM,
				store.product_declaration(&ctx.product_id, ROOM),
				owner,
				RegisteringWorker {
					connection: Some(2),
					connected: move || !linked.is_cancelled(),
					registered: || panic!("a disconnected Worker cannot wake the outbox"),
				},
			));
			assert!(futures::poll!(&mut registration).is_pending(), "registration awaits COMMIT");
			started.recv_timeout(COMMIT_TIMEOUT).expect("the registration reached COMMIT");
			link.cancel();
			if abandoned {
				drop(registration);
				release.send(()).unwrap();
				drop(store.user_action_order.lock().await);
			} else {
				release.send(()).unwrap();
				assert_eq!(registration.await, Ok(UserActionRegistration::NotOwner));
			}
		});
		let route = send(&store, &ctx, "m1").route;
		let expected = if unregistered {
			(None, NativeChatSendRoute::MessagePosted, 0)
		} else {
			(Some(1), NativeChatSendRoute::UserAction, 1)
		};
		assert_eq!(
			(registered_worker(&store, &ctx), route, handed(&mut actions).len()),
			expected,
			"unregistered: {unregistered}, abandoned: {abandoned}"
		);
	}
}

#[test]
fn a_worker_that_disconnects_as_its_runtime_is_replaced_leaves_no_registration() {
	let (_dir, store, ctx, _actions) = registered_room();
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	let owner = store.user_action_owner().unwrap();
	let link = CancellationToken::default();
	let linked = link.clone();
	let (started, release) = pause_next_commit(&store);
	block_on(async {
		let mut registration = Box::pin(store.register_worker(
			&ctx.product_id,
			ROOM,
			store.product_declaration(&ctx.product_id, ROOM),
			owner,
			RegisteringWorker {
				connection: Some(2),
				connected: move || !linked.is_cancelled(),
				registered: || panic!("a disconnected Worker cannot wake the outbox"),
			},
		));
		assert!(futures::poll!(&mut registration).is_pending(), "registration awaits COMMIT");
		started.recv_timeout(COMMIT_TIMEOUT).expect("the registration reached COMMIT");
		link.cancel();
		let (sender, _later) = mpsc::unbounded();
		store.install_user_actions(sink(sender), signed_in(), ProductRoomRoutes::default());
		release.send(()).unwrap();
		assert_eq!(registration.await, Ok(UserActionRegistration::NotOwner));
	});
	let registered_owner = block_on(store.read(|conn| {
		Ok(conn.query_row(
			r#"
				SELECT user_actions
				FROM chat_rooms
				WHERE room_id = ?1
			"#,
			[ROOM],
			|row| row.get::<_, i64>(0),
		)?)
	}))
	.unwrap();
	assert_eq!(registered_owner, 0, "the room is left as nobody registered it");
}

#[test]
fn a_registration_whose_restore_fails_does_not_route_the_room() {
	use std::sync::atomic::{AtomicBool, Ordering};

	// The Worker disconnects during COMMIT and the write that puts back the
	// earlier registration fails. The row then names this runtime, but no
	// Worker registered the room, so a message must keep the posted route.
	let (_dir, store, ctx, mut actions) = registered_room();
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	let owner = store.user_action_owner().unwrap();
	block_on(store.write(|conn| {
		conn.execute_batch(
			r#"
				CREATE TRIGGER fail_restore BEFORE UPDATE OF user_actions ON chat_rooms
				WHEN NEW.user_actions = 0
				BEGIN SELECT RAISE(ABORT, 'restore failed'); END;
			"#,
		)?;
		Ok(())
	}))
	.unwrap();
	let connected = AtomicBool::new(true);
	let registration = block_on(store.register_worker(
		&ctx.product_id,
		ROOM,
		store.product_declaration(&ctx.product_id, ROOM),
		owner,
		RegisteringWorker {
			connection: Some(8),
			connected: move || connected.swap(false, Ordering::SeqCst),
			registered: || panic!("a failed registration cannot wake the outbox"),
		},
	));
	assert!(matches!(registration, Err(ChatStoreError::Database { .. })), "{registration:?}");

	assert_eq!(send(&store, &ctx, "m1").route, NativeChatSendRoute::MessagePosted);
	assert!(handed(&mut actions).is_empty(), "no action waits for a Worker");
}

/// A Worker connection that records the actions it takes and acknowledges
/// each one.
#[derive(Default)]
struct RecordingWorker(Mutex<Vec<ChatUserAction>>);

impl crate::runtime::ChatUserActionLink for RecordingWorker {
	fn user_action(
		&self,
		request: truapi::latest::ProductChatUserActionRequest,
		_session: CancellationToken,
	) -> futures::future::BoxFuture<
		'static,
		Result<
			truapi::latest::ProductChatUserActionResponse,
			truapi::CallError<truapi::latest::ProductChatUserActionError>,
		>,
	> {
		self.0.lock().unwrap().push(request.action);
		Box::pin(future::ready(Ok(truapi::latest::ProductChatUserActionResponse::Acknowledged)))
	}

	fn messages_query(
		&self,
		_request: truapi::latest::ProductChatMessagesQueryRequest,
		_session: CancellationToken,
	) -> futures::future::BoxFuture<
		'static,
		Result<
			truapi::latest::ProductChatMessagesQueryResponse,
			truapi::CallError<truapi::latest::ProductChatQueryError>,
		>,
	> {
		Box::pin(future::ready(Err(truapi::CallError::Unsupported)))
	}

	fn reactions_query(
		&self,
		_request: truapi::latest::ProductChatReactionsQueryRequest,
		_session: CancellationToken,
	) -> futures::future::BoxFuture<
		'static,
		Result<
			truapi::latest::ProductChatReactionsQueryResponse,
			truapi::CallError<truapi::latest::ProductChatQueryError>,
		>,
	> {
		Box::pin(future::ready(Err(truapi::CallError::Unsupported)))
	}
}

#[test]
fn a_worker_that_disconnects_while_its_registration_waits_cannot_displace_the_live_one() {
	use crate::{Spawner, runtime::ChatUserActions, time::ManualTimer};

	let (_dir, _path, store) = open_store();
	let store = Arc::new(store);
	let ctx = product_ctx(PRODUCT);
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	let timer = Arc::new(ManualTimer::default());
	let actions =
		Arc::new(ChatUserActions::new(std::sync::Weak::new(), Spawner::for_test(), timer));
	assert!(actions.install(store.clone(), signed_in()), "the runtime owns the store");
	let live = Arc::new(RecordingWorker::default());
	actions.link(&ctx.product_id, 1, live.clone());
	let register = |connection| {
		actions.register(
			&ctx.product_id,
			connection,
			ROOM,
			actions.room_declaration(&ctx.product_id, ROOM),
		)
	};
	assert_eq!(block_on(register(1)), Ok(()));
	let leaving = Arc::new(RecordingWorker::default());
	actions.link(&ctx.product_id, 2, leaving.clone());

	block_on(async {
		let order = store.user_action_order.lock().await;
		let mut registration = core::pin::pin!(register(2));
		assert!(futures::poll!(&mut registration).is_pending(), "the registration waits its turn");
		actions.unlink(&ctx.product_id, 2);
		drop(order);
		assert_eq!(registration.await, Err(truapi::CallError::Unsupported));
	});

	assert_eq!(send(&store, &ctx, "m1").route, NativeChatSendRoute::UserAction);
	crate::test_support::wait_until(
		|| live.0.lock().unwrap().len() == 1,
		"the Worker that registered the room takes the send",
	);
	assert!(leaving.0.lock().unwrap().is_empty(), "the disconnected Worker took nothing");
}

#[test]
fn a_room_declaration_outlives_the_runtime_but_not_the_next_declaration() {
	let (_dir, store, ctx, _) = registered_room();
	let declaration = store.product_declaration(&ctx.product_id, ROOM);
	let owner =
		store.install_user_actions(Box::new(Some), signed_in(), ProductRoomRoutes::default());
	store.release_user_actions(owner);
	assert!(!declaration.is_cancelled(), "ownership did not change the room");
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	assert!(declaration.is_cancelled(), "the original declaration must no longer admit writes");
}

#[test]
fn an_unregistered_post_waiting_behind_a_redeclaration_cannot_enter_the_new_room() {
	// An unregistered room has no Worker channel to close, so the post must
	// carry the declaration it was made in.
	let (_dir, store, ctx, mut actions) = registered_room();
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	let (started, release) = pause_next_commit(&store);
	block_on(async {
		let mut replacement = store.create_chat_room(
			&ctx,
			ROOM.into(),
			room_request("replacement", ChatRoomConfig::default()),
		);
		assert!(futures::poll!(&mut replacement).is_pending(), "the room change awaits COMMIT");
		started.recv_timeout(COMMIT_TIMEOUT).expect("the room change reached COMMIT");
		let mut send = core::pin::pin!(store.append_user_message(
			&ctx.product_id,
			ROOM,
			None,
			ChatMessageBody::Text { text: "stale".into() },
			None,
			None,
		));
		assert!(futures::poll!(&mut send).is_pending(), "the post waits for the room change");
		release.send(()).unwrap();
		replacement.await.unwrap();
		assert_eq!(send.await, Err(ChatStoreError::NotConfigured));
	});
	assert!(messages(&store, &ctx, ROOM).is_empty(), "no stale MessagePosted is stored");
	assert!(handed(&mut actions).is_empty(), "no action reaches a new Worker");
}

#[test]
fn a_registration_waiting_behind_a_redeclaration_cannot_register_the_new_room() {
	let (_dir, store, ctx, mut actions) = registered_room();
	let owner = store.user_action_owner().unwrap();
	let (started, release) = pause_next_commit(&store);
	block_on(async {
		let mut replacement = store.create_chat_room(
			&ctx,
			ROOM.into(),
			room_request("replacement", ChatRoomConfig::default()),
		);
		assert!(futures::poll!(&mut replacement).is_pending(), "the room change awaits COMMIT");
		started.recv_timeout(COMMIT_TIMEOUT).expect("the room change reached COMMIT");
		let mut registration = core::pin::pin!(store.register_worker(
			&ctx.product_id,
			ROOM,
			store.product_declaration(&ctx.product_id, ROOM),
			owner,
			RegisteringWorker {
				connection: Some(2),
				connected: || true,
				registered: || panic!("a stale registration cannot wake the outbox"),
			},
		));
		assert!(
			futures::poll!(&mut registration).is_pending(),
			"the registration waits for the room change"
		);
		release.send(()).unwrap();
		replacement.await.unwrap();
		assert_eq!(registration.await, Ok(UserActionRegistration::NotOwner));
	});
	assert_eq!(
		(registered_worker(&store, &ctx), send(&store, &ctx, "m1").route),
		(None, NativeChatSendRoute::MessagePosted),
		"the product registers the new declaration itself"
	);
	assert!(handed(&mut actions).is_empty(), "no action reaches the Worker");
}

#[test]
fn cancelling_a_receipt_at_commit_still_confirms_the_product_window() {
	use crate::test_support;

	let (_dir, _path, store) = open_store();
	let ctx = product_ctx(PRODUCT);
	let config = ChatRoomConfig { product_source: true, reaction_details: false };
	create_room(&store, &ctx, ROOM, config).unwrap();
	let login = signed_in();
	let account = login.current().unwrap().public_key;
	let before = block_on(store.commit_revision()).unwrap();
	let _binding = store.bind_outbox(login, &Spawner::for_test());
	test_support::wait_until(
		|| block_on(store.commit_revision()).unwrap() > before,
		"the initial account refresh completed",
	);
	let entry = block_on(store.enqueue_product_message(
		&account,
		&ctx.product_id,
		ROOM,
		ChatMessageBody::Text { text: "pending".into() },
		None,
	))
	.unwrap();
	let key = ProductRoomKey { product_id: ctx.product_id.clone(), room_id: ROOM.into() };
	let mut events = store.product_rooms().open(key, Arc::default());
	let (started, release) = pause_next_commit(&store);
	let update = ChatFeedUpdate::StatusChanged {
		message_id: entry.message_id.clone(),
		status: ChatMessageStatus::Delivered,
	};
	block_on(async {
		let request = HostChatUpdateFeedRequest { room_id: ROOM.into(), update };
		let mut receipt = Box::pin(store.update_feed_atomic(&ctx, request));
		assert!(futures::poll!(&mut receipt).is_pending(), "the receipt awaits COMMIT");
		started.recv_timeout(COMMIT_TIMEOUT).expect("the receipt reached COMMIT");
		drop(receipt);
		release.send(()).unwrap();
		drop(store.user_action_order.lock().await);
	});
	let mut confirmed = entry.pending_message();
	confirmed.status = ChatMessageStatus::Delivered;
	assert_eq!(
		events.try_recv(),
		Ok(ProductRoomEvent::Feed(Box::new(ChatFeedUpdate::New(confirmed))))
	);
	assert!(block_on(store.outbox_rooms(&account)).unwrap().is_empty(), "no replay after receipt");
}

#[test]
fn dispatch_polls_once_before_releasing_the_declaration_but_waits_outside_it() {
	let (_dir, store, ctx, mut actions) = registered_room();
	send(&store, &ctx, "m1");
	let action = handed(&mut actions).pop().unwrap();
	let unsupported = ChatRoomConfig { product_source: false, reaction_details: true };
	assert_eq!(
		create_room(&store, &ctx, ROOM, unsupported),
		Err(HostChatCreateRoomError::UnsupportedConfig)
	);
	let (started, observed) = std::sync::mpsc::channel();
	let answer = block_on(store.start_user_action(&action, |connection| {
		let store = store.clone();
		let started = started.clone();
		Some(Box::pin(async move {
			let (reply, answer) = oneshot::channel::<()>();
			let serialized = store.user_action_order.try_lock().is_none();
			started.send((connection, serialized, reply)).unwrap();
			answer.await.unwrap();
		}))
	}))
	.expect("the registered Worker starts the call");
	let (connection, serialized, reply) = observed.try_recv().expect("the lazy call was polled");
	assert_eq!((connection, serialized), (1, true));
	assert!(store.user_action_order.try_lock().is_some(), "an answer cannot block room changes");
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	assert!(
		store.action_origin(&ctx.product_id, ROOM).unwrap().worker.is_none(),
		"redeclaration clears Worker preference"
	);
	reply.send(()).unwrap();
	block_on(answer);
}

#[test]
fn a_waiting_write_cannot_be_redirected_to_a_new_runtime_or_session() {
	for replace_runtime in [false, true] {
		let (_dir, store, ctx, mut earlier) = registered_room();
		let (sender, mut later) = mpsc::unbounded();
		block_on(async {
			let order = store.user_action_order.lock().await;
			let mut write = core::pin::pin!(store.append_user_message(
				&ctx.product_id,
				ROOM,
				Some("m1".into()),
				ChatMessageBody::Text { text: "original session".into() },
				None,
				None,
			));
			assert!(futures::poll!(&mut write).is_pending(), "the store is still busy");
			if replace_runtime {
				store.install_user_actions(sink(sender), signed_in(), ProductRoomRoutes::default());
			} else {
				let session = store.lock_routes().owner.as_ref().unwrap().session.clone();
				session.clear_session();
				session.set_session(crate::test_support::session_info());
			}
			drop(order);
			assert_eq!(write.await, Err(ChatStoreError::NotConfigured));
		});
		assert_eq!(register(&store, &ctx, ROOM), REGISTERED);
		assert_eq!((handed(&mut earlier).len(), handed(&mut later).len()), (0, 0));
		assert!(messages(&store, &ctx, ROOM).is_empty(), "nothing is posted on the legacy route");
	}
}

#[test]
fn a_late_refusal_settles_the_send_without_notifying_the_next_session() {
	let (_dir, store, ctx, mut actions) = registered_room();
	send(&store, &ctx, "m1");
	let session = store.lock_routes().owner.as_ref().unwrap().session.clone();
	session.clear_session();
	session.set_session(crate::test_support::session_info());
	let mut notices = store.subscribe_refusals(&ctx.product_id, ROOM);
	block_on(store.settle_user_action(handed(&mut actions).pop().unwrap(), refused())).unwrap();
	assert_eq!(status_of(&store, &ctx, "m1"), ChatMessageStatus::Failed);
	assert!(notices.try_recv().is_err(), "the next session gets no stale refusal");
}

#[test]
fn an_owner_that_was_replaced_neither_registers_nor_releases_the_store() {
	let (_dir, store, ctx, _earlier) = registered_room();
	let earlier_owner = store.user_action_owner().unwrap();
	let (sender, mut later) = mpsc::unbounded();
	let later_owner =
		store.install_user_actions(sink(sender), signed_in(), ProductRoomRoutes::default());

	let registration = block_on(store.register_user_actions(&ctx.product_id, ROOM, earlier_owner));
	store.release_user_actions(earlier_owner);
	assert_eq!(register(&store, &ctx, ROOM), REGISTERED);
	send(&store, &ctx, "m1");

	assert_eq!(
		(registration, store.user_action_owner(), handed(&mut later).len()),
		(Ok(UserActionRegistration::NotOwner), Some(later_owner), 1)
	);
}

#[test]
fn an_action_its_stopped_owner_hands_back_is_refused() {
	// The owner's runtime stopped between the route decision and the hand
	// over: the message must not wait as `Preparing` for a sender that is gone.
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx(PRODUCT);
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	update(&store, &ctx, ROOM, new_message("p1", "contact", "hello")).unwrap();
	store.install_user_actions(Box::new(Some), signed_in(), ProductRoomRoutes::default());
	assert_eq!(register(&store, &ctx, ROOM), REGISTERED);

	let sent = send(&store, &ctx, "m1");
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "p1", "👍")).unwrap();

	let reacted = messages(&store, &ctx, ROOM)
		.iter()
		.any(|message| message.reactions.iter().any(|summary| summary.reacted_by_user));
	assert_eq!(
		(sent.route, status_of(&store, &ctx, "m1"), reacted),
		(NativeChatSendRoute::UserAction, ChatMessageStatus::Failed, false)
	);
}
