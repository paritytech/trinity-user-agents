use super::*;

fn text(text: &str) -> ChatMessageBody {
	ChatMessageBody::Text { text: text.into() }
}

fn entry(id: &str, sent_at: u64) -> ChatOutboxEntry {
	ChatOutboxEntry::new(id.into(), PRODUCT_ROOM, sent_at, text(&format!("text of {id}")), None)
}

/// A room the product keeps, at its first configuration.
const PRODUCT_ROOM: ChatOutboxBinding =
	ChatOutboxBinding { storage: ChatRoomStorage::Product, generation: 1 };

fn message(id: &str, participant_id: &str, timestamp: u64) -> ChatMessage {
	ChatMessage {
		message_id: id.into(),
		origin: ChatMessageOrigin { participant_id: participant_id.into() },
		timestamp,
		body: text(id),
		status: ChatMessageStatus::Read,
		reply: None,
		edited_at: None,
		reactions: vec![],
		request: false,
	}
}

fn summary(emoji: &str, count: u32, reacted_by_user: bool, unseen: bool) -> ChatReactionSummary {
	ChatReactionSummary { emoji: emoji.into(), count, reacted_by_user, unseen }
}

fn acknowledged() -> ChatOutboxAttempt {
	ChatOutboxAttempt::Answered(Box::new(Ok(ProductChatUserActionResponse::Acknowledged)))
}

fn failed(error: CallError<ProductChatUserActionError>) -> ChatOutboxAttempt {
	ChatOutboxAttempt::Answered(Box::new(Err(error)))
}

fn rejected(reason: &str) -> ChatOutboxAttempt {
	failed(CallError::Domain(ProductChatUserActionError::Rejected { reason: reason.into() }))
}

/// Send `action` of `entry` in a room the product keeps and write what
/// `attempt` means.
fn answer(
	entry: &mut ChatOutboxEntry,
	action: &ChatUserAction,
	attempt: ChatOutboxAttempt,
) -> Option<ChatOutboxUndo> {
	let step = chat_outbox_step(action, ChatRoomStorage::Product, entry.refusals, attempt);
	entry.settle(action, &step)
}

/// Send each action of `entry` in turn, each answered `Acknowledged`, and give
/// the actions sent.
fn acknowledge_all(entry: &mut ChatOutboxEntry) -> Vec<ChatUserAction> {
	let mut sent = Vec::new();
	while let Some(action) = entry.next_action() {
		assert!(sent.len() < 16, "an acknowledged action must never come back");
		answer(entry, &action, acknowledged());
		sent.push(action);
	}
	sent
}

/// An entry the product took: only its changes still go.
fn taken(id: &str) -> ChatOutboxEntry {
	let mut entry = entry(id, 1);
	let new_message = entry.next_action().expect("a new entry sends its message");
	answer(&mut entry, &new_message, acknowledged());
	entry
}

#[test]
fn changes_made_before_the_product_has_the_message_go_after_it_in_order() {
	// The product must get the message as the user first wrote it and at the
	// time the user sent it, then the newest edit, then the reactions the
	// user still has. A reaction placed and removed before it left never goes.
	let mut entry = entry("m1", 100);
	entry.edit(text("edited"), 150);
	entry.place_reaction("👍");
	entry.place_reaction("🔥");
	entry.remove_reaction("🔥");

	let sent = acknowledge_all(&mut entry);

	assert_eq!(
		(sent, entry.body.clone(), entry.is_done()),
		(
			vec![
				ChatUserAction::NewMessage {
					body: text("text of m1"),
					reply_to: None,
					message_id: Some("m1".into()),
					timestamp: Some(100),
				},
				ChatUserAction::EditMessage { message_id: "m1".into(), body: text("edited") },
				ChatUserAction::ReactionPlaced { message_id: "m1".into(), emoji: "👍".into() },
			],
			text("edited"),
			true,
		)
	);
}

#[test]
fn a_change_made_while_an_action_is_on_its_way_goes_after_it() {
	// The answer to an action must not swallow a newer change of the user:
	// the product would keep the older state while the user sees the newer.
	let mut entry = taken("m1");
	entry.edit(text("first"), 10);
	let first = entry.next_action().expect("the edit goes");
	entry.edit(text("second"), 20);
	answer(&mut entry, &first, acknowledged());
	let second = entry.next_action().expect("the newer edit goes");
	answer(&mut entry, &second, acknowledged());

	entry.place_reaction("👍");
	let placed = entry.next_action().expect("the reaction goes");
	entry.remove_reaction("👍");
	answer(&mut entry, &placed, acknowledged());
	let removed = entry.next_action().expect("the removal goes");
	answer(&mut entry, &removed, acknowledged());

	assert_eq!(
		(second, removed, entry.body.clone(), entry.is_done()),
		(
			ChatUserAction::EditMessage { message_id: "m1".into(), body: text("second") },
			ChatUserAction::ReactionRemoved { message_id: "m1".into(), emoji: "👍".into() },
			text("second"),
			true,
		)
	);
}

#[test]
fn the_answer_to_a_new_message_depends_on_who_stores_the_room() {
	let new_message = entry("m1", 1).next_action().expect("a new entry sends its message");
	let created = message("m1", "user", 1);
	let attempts = vec![
		(ChatRoomStorage::Host, acknowledged()),
		(ChatRoomStorage::Product, acknowledged()),
		(
			ChatRoomStorage::Product,
			ChatOutboxAttempt::Answered(Box::new(Ok(
				ProductChatUserActionResponse::MessageCreated(created.clone()),
			))),
		),
		(
			ChatRoomStorage::Host,
			ChatOutboxAttempt::Answered(Box::new(Ok(
				ProductChatUserActionResponse::MessageCreated(created.clone()),
			))),
		),
		(ChatRoomStorage::Host, rejected(" spam ")),
		(
			ChatRoomStorage::Product,
			failed(CallError::Domain(ProductChatUserActionError::UnknownRoom)),
		),
		(ChatRoomStorage::Host, failed(CallError::Domain(ProductChatUserActionError::UnknownRoom))),
		(ChatRoomStorage::Host, ChatOutboxAttempt::NoWorker),
		(ChatRoomStorage::Product, ChatOutboxAttempt::NoAnswer),
		(ChatRoomStorage::Product, failed(CallError::Cancelled)),
	];

	let steps: Vec<ChatOutboxStep> = attempts
		.into_iter()
		.map(|(storage, attempt)| chat_outbox_step(&new_message, storage, 0, attempt))
		.collect();

	let delay =
		|reason| ChatOutboxStep::Retry { reason, refusals: 1, after: ChatOutboxWait::Delay };
	assert_eq!(
		steps,
		[
			ChatOutboxStep::Taken { created: None },
			ChatOutboxStep::Taken { created: None },
			ChatOutboxStep::Taken { created: Some(Box::new(created)) },
			ChatOutboxStep::Refused {
				reason: "the product created a message in a room the host stores",
				product_reason: None,
			},
			ChatOutboxStep::Refused {
				reason: "the product rejected the action",
				product_reason: ProductReason::new("spam"),
			},
			ChatOutboxStep::Dropped,
			delay("the product knows no such room"),
			ChatOutboxStep::Retry {
				reason: "no Worker of the product took the room in time",
				refusals: 0,
				after: ChatOutboxWait::Worker,
			},
			delay("the product did not answer in time"),
			delay("the request was cancelled"),
		]
	);
}

#[test]
fn only_a_new_message_goes_again_after_the_product_does_not_know_its_target() {
	// A new message can quote a message the product has not stored yet, so
	// it goes again. An edit or a reaction on a message the product does not
	// know, or in a room that takes no such change, never will.
	let unknown_message = || failed(CallError::Domain(ProductChatUserActionError::UnknownMessage));
	let not_available = || failed(CallError::Domain(ProductChatUserActionError::NotAvailable));
	let new_message = entry("m1", 1).next_action().expect("a new entry sends its message");
	let edit = ChatUserAction::EditMessage { message_id: "m1".into(), body: text("x") };
	let storage = ChatRoomStorage::Product;

	let steps = [
		chat_outbox_step(&new_message, storage, 0, unknown_message()),
		chat_outbox_step(&new_message, storage, 0, not_available()),
		chat_outbox_step(&edit, storage, 0, unknown_message()),
		chat_outbox_step(&edit, storage, 0, not_available()),
	];

	assert_eq!(
		steps.map(|step| matches!(step, ChatOutboxStep::Retry { .. })),
		[true, true, false, false]
	);
}

#[test]
fn an_open_outcome_sends_the_message_again_under_its_id_until_the_limit() {
	// The same id on every send lets the product keep the message once. A
	// product that never settles it must not hold the room forever, and the
	// user may try once more.
	let mut entry = entry("m1", 1);
	let mut sent = Vec::new();
	while let Some(action) = entry.next_action() {
		assert!(sent.len() < 16, "an open outcome must stop at the limit");
		let attempt = failed(CallError::HostFailure { reason: "worker stopped".into() });
		answer(&mut entry, &action, attempt);
		sent.push(action);
	}
	let limit = usize::try_from(CHAT_OUTBOX_REFUSAL_LIMIT).expect("the limit is small");
	let failure = entry.state.clone();
	let retried = entry.retry();

	assert_eq!(
		(sent.len(), sent.iter().all(|action| *action == sent[0]), failure, retried, entry.state),
		(
			limit,
			true,
			ChatOutboxState::Failed(ChatOutboxFailure::GaveUp),
			true,
			ChatOutboxState::Sending
		)
	);
}

#[test]
fn a_refused_message_fails_for_good_and_holds_back_no_other() {
	let mut refused = entry("m1", 1);
	let new_message = refused.next_action().expect("a new entry sends its message");
	answer(&mut refused, &new_message, rejected("too long"));
	let mut retrying = entry("m2", 2);
	let new_message = retrying.next_action().expect("a new entry sends its message");
	answer(&mut retrying, &new_message, ChatOutboxAttempt::NoAnswer);
	let waiting = entry("m3", 3);

	let next = |entries: &[ChatOutboxEntry]| {
		chat_outbox_next(entries).map(|index| entries[index].message_id.clone())
	};
	let state = refused.state.clone();

	assert_eq!(
		(
			state,
			refused.retry(),
			next(&[refused.clone(), retrying.clone(), waiting.clone()]),
			next(&[refused, waiting]),
		),
		(
			ChatOutboxState::Failed(ChatOutboxFailure::Refused {
				product_reason: ProductReason::new("too long"),
			}),
			false,
			Some("m2".into()),
			Some("m3".into()),
		)
	);
}

#[test]
fn a_refused_change_undoes_only_what_the_user_still_shows() {
	// Undoing a change the user replaced meanwhile would throw away the newer
	// change.
	let mut edited = taken("m1");
	edited.edit(text("first"), 10);
	let first = edited.next_action().expect("the edit goes");
	let undo_first = answer(&mut edited, &first, rejected("no"));
	edited.edit(text("second"), 20);
	let second = edited.next_action().expect("the edit goes");
	edited.edit(text("third"), 30);
	let undo_second = answer(&mut edited, &second, rejected("no"));

	let mut reacted = taken("m2");
	reacted.place_reaction("👍");
	let placed = reacted.next_action().expect("the reaction goes");
	let undo_placed = answer(&mut reacted, &placed, rejected("no"));
	reacted.place_reaction("🔥");
	let placed = reacted.next_action().expect("the reaction goes");
	answer(&mut reacted, &placed, acknowledged());
	reacted.remove_reaction("🔥");
	let removed = reacted.next_action().expect("the removal goes");
	let undo_removed = answer(&mut reacted, &removed, rejected("no"));

	assert_eq!(
		(
			undo_first,
			undo_second,
			edited.next_action(),
			undo_placed,
			undo_removed,
			reacted.reactions.clone(),
			reacted.is_done(),
		),
		(
			Some(ChatOutboxUndo::Edit { body: text("text of m1") }),
			None,
			Some(ChatUserAction::EditMessage { message_id: "m1".into(), body: text("third") }),
			Some(ChatOutboxUndo::RemoveReaction { emoji: "👍".into() }),
			Some(ChatOutboxUndo::RestoreReaction { emoji: "🔥".into() }),
			vec!["🔥".to_owned()],
			true,
		)
	);
}

#[test]
fn a_change_that_replaces_the_next_action_starts_its_count_again() {
	// A new edit must get every send the limit allows. A late answer to the
	// edit it replaced must not count against it.
	let unsettled = || failed(CallError::Unsupported);
	let mut entry = taken("m1");
	entry.edit(text("first"), 10);
	let first = entry.next_action().expect("the edit goes");
	for _ in 1..CHAT_OUTBOX_REFUSAL_LIMIT {
		answer(&mut entry, &first, unsettled());
	}
	let counted = entry.refusals;
	entry.edit(text("second"), 20);
	let replaced = entry.refusals;
	answer(&mut entry, &first, unsettled());
	let second = entry.next_action().expect("the newer edit goes");
	let step = chat_outbox_step(&second, ChatRoomStorage::Product, entry.refusals, unsettled());

	assert_eq!(
		(counted, replaced, entry.refusals, matches!(step, ChatOutboxStep::Retry { .. })),
		(CHAT_OUTBOX_REFUSAL_LIMIT - 1, 0, 0, true)
	);
}

#[test]
fn only_a_new_message_goes_again_when_the_product_may_have_it() {
	// A repeated message carries its id, so the product keeps it once. A
	// repeated edit or reaction carries none: arriving after a newer change,
	// it would undo that change. It goes again only when the answer proves
	// the product did not apply it.
	let new_message = entry("m1", 1).next_action().expect("a new entry sends its message");
	let reaction = ChatUserAction::ReactionPlaced { message_id: "m1".into(), emoji: "👍".into() };
	let storage = ChatRoomStorage::Host;
	let maybe_applied = || {
		[
			ChatOutboxAttempt::NoAnswer,
			failed(CallError::HostFailure { reason: "worker stopped".into() }),
			failed(CallError::MalformedFrame { reason: "bad answer".into() }),
			failed(CallError::Cancelled),
		]
	};
	let not_applied = || {
		[
			ChatOutboxAttempt::NoWorker,
			failed(CallError::Denied),
			failed(CallError::Unsupported),
			failed(CallError::Domain(ProductChatUserActionError::UnknownRoom)),
		]
	};
	let goes_again = |action: &ChatUserAction, attempts: [ChatOutboxAttempt; 4]| {
		attempts.map(|attempt| {
			matches!(chat_outbox_step(action, storage, 0, attempt), ChatOutboxStep::Retry { .. })
		})
	};

	assert_eq!(
		[
			goes_again(&new_message, maybe_applied()),
			goes_again(&reaction, maybe_applied()),
			goes_again(&reaction, not_applied()),
		],
		[[true; 4], [false; 4], [true; 4]]
	);
}

#[test]
fn an_edit_the_product_may_have_stays_shown_and_does_not_go_again() {
	let mut entry = taken("m1");
	entry.edit(text("edited"), 10);
	let edit = entry.next_action().expect("the edit goes");

	let undo = answer(&mut entry, &edit, ChatOutboxAttempt::NoAnswer);

	assert_eq!((undo, entry.body.clone(), entry.is_done()), (None, text("edited"), true));
}

#[test]
fn a_room_waits_longer_after_each_send_that_does_not_settle() {
	let delays: Vec<u64> =
		(0..=8).map(|retries| chat_outbox_retry_delay(retries).as_secs()).collect();

	assert_eq!(
		(delays, chat_outbox_retry_delay(u32::MAX)),
		(vec![2, 2, 4, 8, 16, 32, 60, 60, 60], Duration::from_secs(60))
	);
}

#[test]
fn the_view_shows_each_waiting_message_once_at_its_time() {
	// A waiting message shows where the user sent it, and the product's copy
	// replaces it as soon as the window holds it, with the changes that still
	// wait shown on that copy.
	let mut early = entry("early", 100);
	early.edit(text("early, edited"), 150);
	let mut reacted = taken("reacted");
	reacted.sent_at = 300;
	reacted.place_reaction("👍");
	let mut late = entry("late", 400);
	let new_message = late.next_action().expect("a new entry sends its message");
	answer(&mut late, &new_message, rejected("no"));
	let window = vec![message("contact", "contact", 200), message("reacted", "user", 300)];

	let view = chat_outbox_view(window, &[early, reacted, late], true);

	let shown: Vec<_> = view
		.into_iter()
		.map(|ChatOutboxShown { message, outbox }| {
			let reactions: Vec<_> = message
				.reactions
				.into_iter()
				.map(|summary| (summary.emoji, summary.reacted_by_user))
				.collect();
			(message.message_id, message.status, message.body, reactions, outbox)
		})
		.collect();
	let refused = ChatOutboxStatus::Failed {
		failure: ChatOutboxFailure::Refused { product_reason: ProductReason::new("no") },
		retryable: false,
	};
	assert_eq!(
		shown,
		[
			(
				"early".into(),
				ChatMessageStatus::Preparing,
				text("early, edited"),
				vec![],
				Some(ChatOutboxStatus::Sending),
			),
			("contact".into(), ChatMessageStatus::Read, text("contact"), vec![], None),
			(
				"reacted".into(),
				ChatMessageStatus::Read,
				text("reacted"),
				vec![("👍".into(), true)],
				None,
			),
			("late".into(), ChatMessageStatus::Failed, text("text of late"), vec![], Some(refused)),
		]
	);
}

#[test]
fn a_matching_id_does_not_put_a_pending_edit_on_another_participants_message() {
	let peer = message("same", "peer", 100);
	let mut waiting = entry("same", 101);
	waiting.edit(text("my edit"), 102);
	let view = chat_outbox_view(vec![peer.clone()], &[waiting], true);
	assert_eq!(view, [ChatOutboxShown { message: peer, outbox: None }]);
}

#[test]
fn a_window_of_older_pages_shows_no_waiting_message() {
	// A message the user just sent belongs after the newest one: among older
	// pages it would show in the wrong place. A message the window holds
	// still shows the change that waits for it.
	let waiting = entry("waiting", 100);
	let mut reacted = taken("reacted");
	reacted.place_reaction("👍");
	let window = vec![message("reacted", "user", 50)];

	let view = chat_outbox_view(window, &[waiting, reacted], false);

	let shown: Vec<_> = view
		.into_iter()
		.map(|shown| (shown.message.message_id, shown.message.reactions.len(), shown.outbox))
		.collect();
	assert_eq!(shown, [("reacted".into(), 1, None)]);
}

#[test]
fn only_a_message_that_gave_up_can_be_retried() {
	// Retrying a refused message gets the same answer, and a stale one would
	// go on terms the user did not send it on: only the user sends its text
	// again, as a new message.
	let status_after = |failure: ChatOutboxFailure| {
		let mut entry = entry("m1", 1);
		entry.state = ChatOutboxState::Failed(failure);
		entry.status()
	};

	assert_eq!(
		[
			entry("m1", 1).status(),
			taken("m1").status(),
			status_after(ChatOutboxFailure::GaveUp),
			status_after(ChatOutboxFailure::Stale),
			status_after(ChatOutboxFailure::Refused { product_reason: None }),
		],
		[
			Some(ChatOutboxStatus::Sending),
			None,
			Some(ChatOutboxStatus::Failed { failure: ChatOutboxFailure::GaveUp, retryable: true }),
			Some(ChatOutboxStatus::Failed { failure: ChatOutboxFailure::Stale, retryable: false }),
			Some(ChatOutboxStatus::Failed {
				failure: ChatOutboxFailure::Refused { product_reason: None },
				retryable: false,
			}),
		]
	);
}

#[test]
fn the_view_counts_the_users_reaction_once_beside_the_others() {
	let mut reacted = taken("m1");
	reacted.place_reaction("👍");
	let placed = reacted.next_action().expect("the reaction goes");
	answer(&mut reacted, &placed, acknowledged());
	reacted.remove_reaction("👍");
	reacted.place_reaction("🔥");
	let mut copy = message("m1", "user", 1);
	copy.reactions = vec![summary("👍", 2, true, false), summary("🔥", 1, false, true)];

	reacted.show_changes(&mut copy);

	assert_eq!(copy.reactions, [summary("👍", 1, false, false), summary("🔥", 2, true, true)]);
}

#[test]
fn the_route_follows_where_the_room_keeps_its_messages_now() {
	// A message never takes the legacy route from the outbox: a host-stored
	// room waits for a registration rather than fall back to `MessagePosted`.
	let host = ChatOutboxBinding { storage: ChatRoomStorage::Host, generation: 1 };
	let facts = |room, registered, stored| ChatOutboxFacts { room, registered, stored };
	let routes = [
		chat_outbox_route(PRODUCT_ROOM, facts(PRODUCT_ROOM, false, false)),
		chat_outbox_route(host, facts(host, true, true)),
		chat_outbox_route(host, facts(host, false, true)),
		chat_outbox_route(host, facts(host, true, false)),
	];

	assert_eq!(
		routes,
		[
			ChatOutboxRoute::Send,
			ChatOutboxRoute::Send,
			ChatOutboxRoute::AwaitRegistration,
			ChatOutboxRoute::Drop,
		]
	);
}

#[test]
fn an_entry_goes_only_while_the_room_is_bound_as_when_the_user_acted() {
	// Old work must never go on new terms: not after the room moved to the
	// other side, and not after it changed and changed back, which moves its
	// generation on twice.
	let host_now = ChatOutboxBinding { storage: ChatRoomStorage::Host, generation: 2 };
	let back_again = ChatOutboxBinding { storage: ChatRoomStorage::Product, generation: 3 };
	let facts = |room| ChatOutboxFacts { room, registered: true, stored: true };

	assert_eq!(
		[
			chat_outbox_route(PRODUCT_ROOM, facts(host_now)),
			chat_outbox_route(PRODUCT_ROOM, facts(back_again)),
		],
		[ChatOutboxRoute::Stale, ChatOutboxRoute::Stale]
	);
}

#[test]
fn a_stale_entry_keeps_an_unsent_message_and_drops_waiting_changes() {
	// The user's text stays for them to send again as a new message; a change
	// on a message the product has cannot go on the room's new terms.
	let mut unsent = entry("m1", 1);
	unsent.make_stale();
	let mut delivered = taken("m2");
	delivered.edit(text("edited"), 10);
	delivered.place_reaction("👍");
	delivered.make_stale();
	let retried = unsent.retry();

	assert_eq!(
		(
			unsent.state.clone(),
			unsent.body.clone(),
			unsent.next_action(),
			retried,
			delivered.is_done(),
			chat_outbox_next(&[unsent, delivered]),
		),
		(
			ChatOutboxState::Failed(ChatOutboxFailure::Stale),
			text("text of m1"),
			None,
			false,
			true,
			None,
		)
	);
}

#[test]
fn a_worker_that_does_not_register_the_room_holds_it_only_so_long() {
	// Nothing left the host, so even an edit goes again. Each such wait
	// counts, so a product that stopped registering the room does not hold
	// its outbox for good.
	let edit = ChatUserAction::EditMessage { message_id: "m1".into(), body: text("x") };
	let step = |refusals| {
		chat_outbox_step(&edit, ChatRoomStorage::Host, refusals, ChatOutboxAttempt::NotRegistered)
	};
	let reason = "the Worker of the product did not register the room in time";

	assert_eq!(
		[step(0), step(CHAT_OUTBOX_REFUSAL_LIMIT - 1)],
		[
			ChatOutboxStep::Retry { reason, refusals: 1, after: ChatOutboxWait::Delay },
			ChatOutboxStep::Refused { reason, product_reason: None },
		]
	);
}

#[test]
fn a_known_refusal_at_the_limit_undoes_a_change_but_a_lost_answer_does_not() {
	let mut pending = taken("m1");
	pending.place_reaction("👍");
	let action = pending.next_action().unwrap();
	let settle = |attempt| {
		let mut entry = pending.clone();
		let step = chat_outbox_step(
			&action,
			ChatRoomStorage::Host,
			CHAT_OUTBOX_REFUSAL_LIMIT - 1,
			attempt,
		);
		let undo = entry.settle(&action, &step);
		(undo, entry.reactions)
	};
	for attempt in [
		failed(CallError::Denied),
		failed(CallError::Unsupported),
		ChatOutboxAttempt::NotRegistered,
	] {
		assert_eq!(
			settle(attempt),
			(Some(ChatOutboxUndo::RemoveReaction { emoji: "👍".into() }), vec![])
		);
	}
	assert_eq!(settle(ChatOutboxAttempt::NoAnswer), (None, vec!["👍".to_owned()]));
}
