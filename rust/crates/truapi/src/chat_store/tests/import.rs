//! Legacy imports, ownership and badge projections.

use super::{
	ChatCustomBody, ChatCustomMessage, ChatFeedOutcome, ChatImportOutcome, ChatMessageAuthor,
	ChatMessageBody, ChatMessageStatus, ChatPlatform, ChatReactionSummary, ChatRoomConfig,
	ChatRoomFooter, ChatRoomRegistrationStatus, ChatStoreError, HostChatCreateRoomError,
	HostChatUpdateFeedError, ImageSource, ImportedChatReaction, ImportedProductRoom,
	LegacyRoomOwnership, NativeChatRevision, ROOM, SqliteChatStore, block_on, create_room, edited,
	imported_message, imported_room, messages, new_message, new_reply, open_store, params,
	product_chat_key, product_ctx, room, stored_id, update,
};

#[test]
fn imported_footer_cards_follow_the_same_type_rules_as_product_writes() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("cards.dot");
	let card = |message_type: &str| {
		ChatRoomFooter::Card(ChatCustomMessage {
			message_type: message_type.into(),
			payload: vec![1],
		})
	};
	for invalid in ["   ", "answer\u{202e}"] {
		let mut legacy = imported_room(&ctx, ROOM, vec![]);
		legacy.footer = card(invalid);
		std::assert_matches!(
			block_on(store.import_product_room(legacy)),
			Err(ChatStoreError::InvalidData { .. })
		);
	}
	let mut legacy = imported_room(&ctx, ROOM, vec![]);
	legacy.footer = card(" answer ");
	assert_eq!(block_on(store.import_product_room(legacy)), Ok(ChatImportOutcome::Imported));
	assert_eq!(room(&store, &ctx, ROOM).unwrap().footer, card("answer"));
}

#[test]
fn an_imported_room_keeps_ids_order_reactions_replies_unread_and_declaration() {
	let (dir, path, store) = open_store();
	let ctx = product_ctx("import.dot");
	let icon = ImageSource::Inline(vec![0x89, b'P', b'N', b'G']);
	let card_footer = ChatRoomFooter::Card(ChatCustomMessage {
		message_type: "game.card".into(),
		payload: vec![9, 8, 255],
	});
	let mut welcome = imported_message(
		"legacy-1",
		ChatMessageAuthor::Product,
		"product",
		10,
		ChatMessageBody::Text { text: "welcome".into() },
	);
	welcome.status = ChatMessageStatus::Delivered;
	welcome.unread = true;
	welcome.reactions = vec![ImportedChatReaction {
		participant_id: "contact".into(),
		emoji: "👍".into(),
		seen: false,
	}];
	let mut reply = imported_message(
		"legacy-2",
		ChatMessageAuthor::User,
		"user",
		20,
		ChatMessageBody::Text { text: "hello".into() },
	);
	reply.reply_to = Some("legacy-1".into());
	reply.reactions = vec![ImportedChatReaction {
		participant_id: "user".into(),
		emoji: "❤️".into(),
		seen: false,
	}];
	let mut card = imported_message(
		"legacy-3",
		ChatMessageAuthor::Product,
		"product",
		30,
		ChatMessageBody::Custom {
			message: ChatCustomBody { message_type: "game.card".into(), payload: vec![1, 2, 3] },
			alt: Some("Card preview".into()),
		},
	);
	card.edited_at = Some(1_700_000_000_030);
	// Passed out of order: the import keeps the native order inside the room.
	let room_to_import = ImportedProductRoom {
		product_id: ctx.product_id.clone(),
		room_id: "placed-room".into(),
		name: "Placed room".into(),
		icon: Some(icon.clone()),
		footer: card_footer.clone(),
		created_at: 1_600_000_000_000,
		messages: vec![reply.clone(), card.clone(), welcome.clone()],
	};

	assert_eq!(
		block_on(store.import_product_room(room_to_import.clone())),
		Ok(ChatImportOutcome::Imported)
	);
	let revision = block_on(store.commit_revision()).unwrap();
	assert_eq!(
		block_on(store.import_product_room(room_to_import.clone())),
		Ok(ChatImportOutcome::AlreadyImported)
	);
	assert_eq!(block_on(store.commit_revision()).unwrap(), revision);

	let imported = room(&store, &ctx, "placed-room").unwrap();
	assert_eq!(imported.room_id, "placed-room");
	assert_eq!(imported.name, "Placed room");
	assert_eq!(imported.icon, Some(icon));
	assert_eq!(imported.footer, card_footer);
	assert_eq!(imported.config, ChatRoomConfig::default());
	assert_eq!(imported.config_generation, 0);
	assert_eq!(imported.created_at, 1_600_000_000_000);
	assert_eq!(imported.unseen_count, 1);
	assert!(imported.unseen_reaction);
	assert_eq!(imported.last_message.as_ref().unwrap().message_id, "legacy-3");
	assert_eq!(
		imported.last_message.as_ref().unwrap().body,
		ChatMessageBody::Custom {
			message: ChatCustomBody { message_type: "game.card".into(), payload: vec![1, 2, 3] },
			alt: Some("Card preview".into()),
		}
	);
	assert_eq!(imported.last_message.as_ref().unwrap().edited_at, Some(1_700_000_000_030));
	assert_eq!(imported.last_revision, None);

	let stored = messages(&store, &ctx, "placed-room");
	assert_eq!(
		stored.iter().map(|message| message.message_id.as_str()).collect::<Vec<_>>(),
		["legacy-1", "legacy-2", "legacy-3"]
	);
	assert!(stored.windows(2).all(|pair| pair[0].order < pair[1].order));
	assert_eq!(stored[0].author, ChatMessageAuthor::Product);
	assert_eq!(stored[0].status, ChatMessageStatus::Delivered);
	assert_eq!(stored[0].timestamp, 1_700_000_000_010);
	assert!(stored[0].unread);
	assert_eq!(
		stored[0].reactions,
		vec![ChatReactionSummary {
			emoji: "👍".into(),
			count: 1,
			reacted_by_user: false,
			unseen: true,
		}]
	);
	assert_eq!(stored[1].author, ChatMessageAuthor::User);
	assert_eq!(stored[1].reply_to.as_deref(), Some("legacy-1"));
	assert_eq!(stored[1].reply_to_message_id.as_deref(), Some("legacy-1"));
	assert!(!stored[1].unread);
	assert_eq!(
		stored[1].reactions,
		vec![ChatReactionSummary {
			emoji: "❤️".into(),
			count: 1,
			reacted_by_user: true,
			unseen: false,
		}]
	);
	assert_eq!(stored[2].edited_at, Some(1_700_000_000_030));

	// The file keeps the exact same state after a reopen.
	block_on(store.close()).unwrap();
	let reopened = block_on(SqliteChatStore::open(&path)).unwrap();
	assert_eq!(room(&reopened, &ctx, "placed-room"), Some(imported));
	assert_eq!(messages(&reopened, &ctx, "placed-room"), stored);
	assert_eq!(
		block_on(reopened.import_product_room(room_to_import)),
		Ok(ChatImportOutcome::AlreadyImported)
	);

	// The product sees and changes imported messages under the same ids.
	assert_eq!(
		update(&reopened, &ctx, "placed-room", edited("legacy-1", "edited", 1_700_000_000_100)),
		Ok(ChatFeedOutcome::Applied)
	);
	let edited_message = &messages(&reopened, &ctx, "placed-room")[0];
	assert_eq!(edited_message.body, ChatMessageBody::Text { text: "edited".into() });
	assert_eq!(
		edited_message.revision.as_ref().unwrap().body,
		ChatMessageBody::Text { text: "welcome".into() }
	);
	assert_eq!(
		update(&reopened, &ctx, "placed-room", new_reply("answer-1", "on it", "legacy-2")),
		Ok(ChatFeedOutcome::Applied)
	);
	let answered = messages(&reopened, &ctx, "placed-room");
	let answer = answered.last().unwrap();
	assert_eq!(answer.message_id, "answer-1");
	assert_eq!(answer.reply_to_message_id.as_deref(), Some("legacy-2"));
	assert_eq!(
		update(&reopened, &ctx, "placed-room", edited("legacy-2", "x", 5)),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::NotOwner })
	);
	assert_eq!(
		update(&reopened, &ctx, "placed-room", new_message("legacy-2", "product", "again")),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::DuplicateMessage })
	);

	// A new host reply can quote an imported message by its exact id.
	let reply = block_on(reopened.append_user_message(
		&ctx.product_id,
		"placed-room",
		Some("host-reply-1".into()),
		ChatMessageBody::Text { text: "new".into() },
		Some("legacy-1".into()),
		None,
	))
	.map(|sent| sent.message)
	.unwrap();
	assert_eq!(reply.reply_to_message_id.as_deref(), Some("legacy-1"));
	drop(dir);
}

#[test]
fn an_imported_room_that_was_deleted_does_not_come_back() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("deleted.dot");
	let room_to_import = ImportedProductRoom {
		name: "Imported room".into(),
		footer: ChatRoomFooter::Empty,
		..imported_room(
			&ctx,
			"gone",
			vec![imported_message(
				"old-1",
				ChatMessageAuthor::Product,
				"product",
				1,
				ChatMessageBody::Text { text: "old".into() },
			)],
		)
	};
	assert_eq!(
		block_on(store.import_product_room(room_to_import.clone())),
		Ok(ChatImportOutcome::Imported)
	);
	assert_eq!(room(&store, &ctx, "gone").unwrap().footer, ChatRoomFooter::Empty);
	assert!(block_on(store.delete_room(&ctx.product_id, "gone")).unwrap());
	assert_eq!(block_on(store.list_rooms(&ctx.product_id)).unwrap(), vec![]);

	// The legacy rows still exist on the native side; a retry must not
	// resurface the deleted room or its messages.
	assert_eq!(
		block_on(store.import_product_room(room_to_import.clone())),
		Ok(ChatImportOutcome::AlreadyImported)
	);
	assert_eq!(block_on(store.list_rooms(&ctx.product_id)).unwrap(), vec![]);
	assert!(messages(&store, &ctx, "gone").is_empty());

	// A product that recreates the same room id gets it empty, and a later
	// import call still leaves that new room alone.
	assert_eq!(
		create_room(&store, &ctx, "gone", ChatRoomConfig::default()),
		Ok(ChatRoomRegistrationStatus::New)
	);
	assert_eq!(
		block_on(store.import_product_room(room_to_import)),
		Ok(ChatImportOutcome::AlreadyImported)
	);
	assert!(messages(&store, &ctx, "gone").is_empty());
}

#[test]
fn an_imported_edit_keeps_the_last_revision_and_later_edits_follow_the_store_rule() {
	let (_dir, path, store) = open_store();
	let ctx = product_ctx("edits.dot");
	let text = |text: &str| ChatMessageBody::Text { text: text.into() };
	let card_body = ChatMessageBody::Custom {
		message: ChatCustomBody { message_type: "game.card".into(), payload: vec![4, 2] },
		alt: Some("Card".into()),
	};

	// A user message edited from "first" to "second", "third" and "fourth" keeps
	// "fourth" and the revision it replaced.
	let mut edited_three_times =
		imported_message("u1", ChatMessageAuthor::User, "user", 10, text("fourth"));
	edited_three_times.edited_at = Some(1_700_000_000_300);
	edited_three_times.revision =
		Some(NativeChatRevision { body: text("third"), edited_at: Some(1_700_000_000_200) });
	let mut card =
		imported_message("p1", ChatMessageAuthor::Product, "product", 20, card_body.clone());
	card.unread = true;
	card.reactions = vec![ImportedChatReaction {
		participant_id: "product".into(),
		emoji: "🎲".into(),
		seen: false,
	}];
	let mut reply_to_edited =
		imported_message("u2", ChatMessageAuthor::User, "user", 30, text("ok"));
	reply_to_edited.reply_to = Some("u1".into());
	// A message edited once keeps its original body, which had no edit mark.
	let mut edited_once =
		imported_message("u3", ChatMessageAuthor::User, "user", 40, text("after"));
	edited_once.edited_at = Some(1_700_000_000_500);
	edited_once.revision = Some(NativeChatRevision { body: text("before"), edited_at: None });
	let legacy = imported_room(
		&ctx,
		ROOM,
		vec![edited_once.clone(), card, reply_to_edited, edited_three_times],
	);

	assert_eq!(
		block_on(store.import_product_room(legacy.clone())),
		Ok(ChatImportOutcome::Imported)
	);

	let stored = messages(&store, &ctx, ROOM);
	assert_eq!(
		stored
			.iter()
			.map(|message| (
				message.message_id.as_str(),
				message.body.clone(),
				message.edited_at,
				message.revision.clone()
			))
			.collect::<Vec<_>>(),
		vec![
			(
				"u1",
				text("fourth"),
				Some(1_700_000_000_300),
				Some(NativeChatRevision {
					body: text("third"),
					edited_at: Some(1_700_000_000_200)
				})
			),
			("p1", card_body, None, None),
			("u2", text("ok"), None, None),
			(
				"u3",
				text("after"),
				Some(1_700_000_000_500),
				Some(NativeChatRevision { body: text("before"), edited_at: None })
			),
		]
	);
	assert_eq!(stored[0].timestamp, 1_700_000_000_010);
	assert_eq!(stored[2].reply_to_message_id.as_deref(), Some("u1"));
	assert!(stored[1].unread, "an edit elsewhere must not mark the unread card seen");
	assert!(stored[1].reactions[0].unseen, "the product reaction stays unseen after the import");

	// The chat list draws the current body with its edit mark and revision.
	let summary = room(&store, &ctx, ROOM).unwrap();
	let last = summary.last_message.unwrap();
	assert_eq!(
		(last.message_id.as_str(), last.body, last.edited_at),
		("u3", text("after"), Some(1_700_000_000_500))
	);
	assert_eq!(
		summary.last_revision,
		Some(NativeChatRevision { body: text("before"), edited_at: None })
	);
	assert_eq!(summary.unseen_count, 1);

	// Only the current body is searchable.
	let found = |query: &str| {
		block_on(store.search_messages(&ctx.product_id, query, 10))
			.unwrap()
			.into_iter()
			.map(|message| message.message_id)
			.collect::<Vec<_>>()
	};
	assert_eq!(found("fourth"), ["u1"]);
	assert!(found("third").is_empty(), "a replaced text must not match a search");

	// A later edit keeps exactly one earlier revision: the imported current body.
	let reedited = block_on(store.edit_user_message(
		&ctx.product_id,
		ROOM,
		"u1",
		text("fifth"),
		Some(1_700_000_000_900),
	))
	.unwrap();
	assert_eq!(
		(reedited.body, reedited.edited_at, reedited.revision),
		(
			text("fifth"),
			Some(1_700_000_000_900),
			Some(NativeChatRevision { body: text("fourth"), edited_at: Some(1_700_000_000_300) })
		)
	);

	// A reopen keeps the state, and the import never runs twice.
	let current = messages(&store, &ctx, ROOM);
	block_on(store.close()).unwrap();
	let reopened = block_on(SqliteChatStore::open(&path)).unwrap();
	assert_eq!(messages(&reopened, &ctx, ROOM), current);
	assert_eq!(
		block_on(reopened.import_product_room(legacy)),
		Ok(ChatImportOutcome::AlreadyImported)
	);
	assert_eq!(messages(&reopened, &ctx, ROOM), current);
}

#[test]
fn an_imported_revision_must_belong_to_an_edit() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("bad-revision.dot");
	let edited = |revision: NativeChatRevision| {
		let mut message = imported_message(
			"u1",
			ChatMessageAuthor::User,
			"user",
			1,
			ChatMessageBody::Text { text: "now".into() },
		);
		message.edited_at = Some(1_700_000_000_100);
		message.revision = Some(revision);
		message
	};
	let before = block_on(store.commit_revision()).unwrap();

	let mut unmarked = edited(NativeChatRevision {
		body: ChatMessageBody::Text { text: "then".into() },
		edited_at: None,
	});
	unmarked.edited_at = None;
	let unsupported_body = edited(NativeChatRevision {
		body: ChatMessageBody::RichText { text: Some("then".into()), media: Vec::new() },
		edited_at: None,
	});
	let newer = edited(NativeChatRevision {
		body: ChatMessageBody::Text { text: "then".into() },
		edited_at: Some(1_700_000_000_101),
	});
	for (room_id, message) in [("unmarked", unmarked), ("rich", unsupported_body), ("newer", newer)]
	{
		let error =
			block_on(store.import_product_room(imported_room(&ctx, room_id, vec![message])))
				.unwrap_err();
		assert!(matches!(error, ChatStoreError::InvalidData { .. }), "{room_id}: {error:?}");
		assert!(room(&store, &ctx, room_id).is_none(), "a refused import must store no room");
		assert_eq!(
			block_on(store.legacy_room_ownership(&ctx.product_id, room_id)),
			Ok(LegacyRoomOwnership::Unknown)
		);
	}
	assert_eq!(block_on(store.commit_revision()).unwrap(), before);
}

#[test]
fn an_import_that_cannot_keep_the_data_stores_nothing() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("bad-import.dot");
	let valid = |id: &str| {
		imported_message(
			id,
			ChatMessageAuthor::Product,
			"product",
			1,
			ChatMessageBody::Text { text: "ok".into() },
		)
	};
	let before = block_on(store.commit_revision()).unwrap();

	// An unsupported body kind fails the whole room.
	let mut rich = valid("rich-1");
	rich.body = ChatMessageBody::RichText { text: Some("hi".into()), media: Vec::new() };
	let error =
		block_on(store.import_product_room(imported_room(&ctx, "rich", vec![valid("ok-1"), rich])))
			.unwrap_err();
	assert!(matches!(error, ChatStoreError::InvalidData { .. }), "{error:?}");
	assert!(room(&store, &ctx, "rich").is_none());
	assert_eq!(block_on(store.commit_revision()).unwrap(), before);

	// A reply to a message the room does not hold fails safely instead of
	// dropping the link.
	let mut orphan = valid("orphan-1");
	orphan.reply_to = Some("outside".into());
	let error = block_on(store.import_product_room(imported_room(&ctx, "orphan", vec![orphan])))
		.unwrap_err();
	assert!(matches!(error, ChatStoreError::InvalidData { .. }), "{error:?}");
	assert!(room(&store, &ctx, "orphan").is_none());

	// The same message id twice in one room.
	let error = block_on(store.import_product_room(imported_room(
		&ctx,
		"twice",
		vec![valid("same"), valid("same")],
	)))
	.unwrap_err();
	assert!(matches!(error, ChatStoreError::ImportConflict { .. }), "{error:?}");
	assert!(room(&store, &ctx, "twice").is_none());

	// An id that the room's stored-id prefix would shorten on the wire.
	let prefixed = format!("{}/m1", product_chat_key(&ctx.product_id, "prefixed"));
	let error = block_on(store.import_product_room(imported_room(
		&ctx,
		"prefixed",
		vec![valid(&prefixed)],
	)))
	.unwrap_err();
	assert!(matches!(error, ChatStoreError::InvalidData { .. }), "{error:?}");
	assert!(room(&store, &ctx, "prefixed").is_none());

	// An empty message id and an empty reaction are refused.
	let error = block_on(store.import_product_room(imported_room(&ctx, "empty", vec![valid("")])))
		.unwrap_err();
	assert!(matches!(error, ChatStoreError::InvalidData { .. }), "{error:?}");
	let mut bad_reaction = valid("react-1");
	bad_reaction.reactions = vec![
		ImportedChatReaction { participant_id: "user".into(), emoji: "👍".into(), seen: true },
		ImportedChatReaction { participant_id: "user".into(), emoji: "👍".into(), seen: true },
	];
	let error =
		block_on(store.import_product_room(imported_room(&ctx, "react", vec![bad_reaction])))
			.unwrap_err();
	assert!(matches!(error, ChatStoreError::InvalidData { .. }), "{error:?}");

	// A room that already exists in the store is never overwritten.
	assert_eq!(
		create_room(&store, &ctx, "existing", ChatRoomConfig::default()),
		Ok(ChatRoomRegistrationStatus::New)
	);
	let error =
		block_on(store.import_product_room(imported_room(&ctx, "existing", vec![valid("new-1")])))
			.unwrap_err();
	assert!(matches!(error, ChatStoreError::ImportConflict { .. }), "{error:?}");
	assert!(messages(&store, &ctx, "existing").is_empty());

	// A message id already stored globally in another room collides.
	assert_eq!(
		block_on(store.import_product_room(imported_room(
			&ctx,
			"first-room",
			vec![valid("shared-id")],
		))),
		Ok(ChatImportOutcome::Imported)
	);
	let error = block_on(store.import_product_room(imported_room(
		&ctx,
		"second-room",
		vec![valid("shared-id")],
	)))
	.unwrap_err();
	assert!(matches!(error, ChatStoreError::ImportConflict { .. }), "{error:?}");
	assert!(room(&store, &ctx, "second-room").is_none());
	assert_eq!(messages(&store, &ctx, "first-room").len(), 1);

	// The stored id of a product-pushed message of another room also
	// collides with an imported message id of that exact text.
	create_room(&store, &ctx, "pushed", ChatRoomConfig::default()).unwrap();
	update(&store, &ctx, "pushed", new_message("m1", "product", "hi")).unwrap();
	let pushed_stored_id = stored_id(&ctx, "pushed", "m1");
	let error = block_on(store.import_product_room(imported_room(
		&ctx,
		"collides",
		vec![valid(&pushed_stored_id)],
	)))
	.unwrap_err();
	assert!(matches!(error, ChatStoreError::ImportConflict { .. }), "{error:?}");
	assert!(room(&store, &ctx, "collides").is_none());
}

#[test]
fn imported_rooms_stay_isolated_from_other_rooms_and_products() {
	let (_dir, _path, store) = open_store();
	let first = product_ctx("first.dot");
	let second = product_ctx("second.dot");
	assert_eq!(
		block_on(store.import_product_room(imported_room(
			&first,
			"room-a",
			vec![imported_message(
				"m1",
				ChatMessageAuthor::Product,
				"product",
				1,
				ChatMessageBody::Text { text: "from a".into() },
			)],
		))),
		Ok(ChatImportOutcome::Imported)
	);

	// Another room of the same product does not find the imported message.
	create_room(&store, &first, "room-b", ChatRoomConfig::default()).unwrap();
	assert_eq!(
		update(&store, &first, "room-b", edited("m1", "changed", 5)),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownMessage })
	);
	let reply = block_on(store.append_user_message(
		&first.product_id,
		"room-b",
		Some("reply-b".into()),
		ChatMessageBody::Text { text: "x".into() },
		Some("m1".into()),
		None,
	))
	.map(|sent| sent.message);
	assert!(matches!(reply, Err(ChatStoreError::UnknownMessage)), "{reply:?}");
	// A new message in room-b may reuse the product-visible id; its stored id
	// stays in room-b and leaves room-a's history alone.
	assert_eq!(
		update(&store, &first, "room-b", new_message("m1", "product", "from b")),
		Ok(ChatFeedOutcome::Applied)
	);
	assert_eq!(
		messages(&store, &first, "room-a")[0].body,
		ChatMessageBody::Text { text: "from a".into() }
	);
	assert_eq!(messages(&store, &first, "room-b").len(), 1);
	assert_eq!(
		messages(&store, &first, "room-b")[0].body,
		ChatMessageBody::Text { text: "from b".into() }
	);

	// Another product with the same room id and message id sees nothing.
	create_room(&store, &second, "room-a", ChatRoomConfig::default()).unwrap();
	assert_eq!(
		update(&store, &second, "room-a", edited("m1", "taken", 6)),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownMessage })
	);
	assert!(messages(&store, &second, "room-a").is_empty());
	assert_eq!(
		messages(&store, &first, "room-a")[0].body,
		ChatMessageBody::Text { text: "from a".into() }
	);
}

#[test]
fn a_room_import_notifies_current_room_subscribers() {
	use futures::StreamExt;

	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("notified.dot");
	let mut rooms = ChatPlatform::subscribe_chat_rooms(&store, &ctx);
	let initial = block_on(rooms.next()).unwrap().unwrap();
	assert!(initial.rooms.is_empty());
	let room_to_import = imported_room(&ctx, "fresh", Vec::new());
	assert_eq!(
		block_on(store.import_product_room(room_to_import.clone())),
		Ok(ChatImportOutcome::Imported)
	);
	let item = block_on(rooms.next()).unwrap().unwrap();
	assert_eq!(item.rooms.len(), 1);
	assert_eq!(item.rooms[0].room_id, "fresh");
	assert_eq!(
		block_on(store.import_product_room(room_to_import)),
		Ok(ChatImportOutcome::AlreadyImported)
	);
	let mut cx = core::task::Context::from_waker(futures::task::noop_waker_ref());
	assert!(matches!(rooms.as_mut().poll_next(&mut cx), core::task::Poll::Pending));
}

#[test]
fn a_blocked_legacy_room_stays_native_and_cannot_be_created_or_placed() {
	let (_dir, path, store) = open_store();
	let ctx = product_ctx("blocked.dot");
	assert_eq!(
		block_on(store.legacy_room_ownership(&ctx.product_id, ROOM)),
		Ok(LegacyRoomOwnership::Unknown)
	);
	block_on(store.block_legacy_room(&ctx.product_id, ROOM)).unwrap();
	assert_eq!(
		block_on(store.legacy_room_ownership(&ctx.product_id, ROOM)),
		Ok(LegacyRoomOwnership::Blocked)
	);

	// Neither a product registration nor a host placement may create a Rust
	// copy of the room that stayed native.
	assert!(matches!(
		create_room(&store, &ctx, ROOM, ChatRoomConfig::default()),
		Err(HostChatCreateRoomError::Unknown { .. })
	),);
	assert!(!block_on(store.place_room(&ctx.product_id, ROOM, "Placed")).unwrap());
	assert!(room(&store, &ctx, ROOM).is_none());
	assert!(block_on(store.list_rooms(&ctx.product_id)).unwrap().is_empty());
	// Importing it again is a no-op too.
	assert_eq!(
		block_on(store.import_product_room(imported_room(&ctx, ROOM, Vec::new()))),
		Ok(ChatImportOutcome::AlreadyImported)
	);
	assert!(room(&store, &ctx, ROOM).is_none());

	// The choice survives a reopen, and the core keeps enforcing it.
	block_on(store.close()).unwrap();
	let reopened = block_on(SqliteChatStore::open(&path)).unwrap();
	assert_eq!(
		block_on(reopened.legacy_room_ownership(&ctx.product_id, ROOM)),
		Ok(LegacyRoomOwnership::Blocked)
	);
	assert!(matches!(
		create_room(&reopened, &ctx, ROOM, ChatRoomConfig::default()),
		Err(HostChatCreateRoomError::Unknown { .. })
	));

	// The read-only views expose it as native and give it no Rust badge.
	let conn = rusqlite::Connection::open(&path).unwrap();
	let owner: String = conn
		.query_row(
			"SELECT owner FROM chat_legacy_room_ownership WHERE product_id = ?1 AND room_id = ?2",
			params![ctx.product_id.as_str(), ROOM],
			|row| row.get(0),
		)
		.unwrap();
	assert_eq!(owner, "native");
	let badges: i64 = conn
		.query_row(
			"SELECT COUNT(*) FROM chat_badge_contributions WHERE product_id = ?1 AND room_id = ?2",
			params![ctx.product_id.as_str(), ROOM],
			|row| row.get(0),
		)
		.unwrap();
	assert_eq!(badges, 0);
}

#[test]
fn a_pending_legacy_room_stays_native_read_only_and_imports_after_recovery() {
	let (_dir, path, store) = open_store();
	let ctx = product_ctx("pending.dot");
	block_on(store.mark_legacy_room_pending(&ctx.product_id, ROOM)).unwrap();
	assert_eq!(
		block_on(store.legacy_room_ownership(&ctx.product_id, ROOM)),
		Ok(LegacyRoomOwnership::Pending)
	);

	// A pending room keeps a single owner: no Rust copy can be created or
	// placed while its native history is waiting for the retry.
	assert!(matches!(
		create_room(&store, &ctx, ROOM, ChatRoomConfig::default()),
		Err(HostChatCreateRoomError::Unknown { .. })
	));
	assert!(!block_on(store.place_room(&ctx.product_id, ROOM, "Placed")).unwrap());
	assert!(room(&store, &ctx, ROOM).is_none());

	// A later import succeeds, clears the pending marker and keeps its exact history.
	let message = imported_message(
		"legacy-1",
		ChatMessageAuthor::Product,
		"product",
		1,
		ChatMessageBody::Text { text: "recovered".into() },
	);
	assert_eq!(
		block_on(store.import_product_room(imported_room(&ctx, ROOM, vec![message.clone()]))),
		Ok(ChatImportOutcome::Imported)
	);
	assert_eq!(
		block_on(store.legacy_room_ownership(&ctx.product_id, ROOM)),
		Ok(LegacyRoomOwnership::Imported)
	);
	assert_eq!(block_on(store.list_rooms(&ctx.product_id)).unwrap().len(), 1);
	assert_eq!(messages(&store, &ctx, ROOM)[0].message_id, "legacy-1");

	// The ownership survives a reopen as Rust, not pending or native.
	block_on(store.close()).unwrap();
	let reopened = block_on(SqliteChatStore::open(&path)).unwrap();
	assert_eq!(
		block_on(reopened.legacy_room_ownership(&ctx.product_id, ROOM)),
		Ok(LegacyRoomOwnership::Imported)
	);
	let conn = rusqlite::Connection::open(&path).unwrap();
	let blocks: i64 = conn
		.query_row(
			"SELECT COUNT(*) FROM chat_legacy_room_blocks WHERE product_id = ?1 AND room_id = ?2",
			params![ctx.product_id.as_str(), ROOM],
			|row| row.get(0),
		)
		.unwrap();
	assert_eq!(blocks, 0);
}

#[test]
fn a_permanent_block_cannot_become_pending_or_import() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("blocked-forever.dot");
	block_on(store.block_legacy_room(&ctx.product_id, ROOM)).unwrap();
	block_on(store.mark_legacy_room_pending(&ctx.product_id, ROOM)).unwrap();
	assert_eq!(
		block_on(store.legacy_room_ownership(&ctx.product_id, ROOM)),
		Ok(LegacyRoomOwnership::Blocked)
	);
	assert_eq!(
		block_on(store.import_product_room(imported_room(&ctx, ROOM, Vec::new()))),
		Ok(ChatImportOutcome::AlreadyImported)
	);
}

#[test]
fn the_badge_view_matches_the_projection_and_tombstones_stay_imported() {
	let (_dir, path, store) = open_store();
	let ctx = product_ctx("tombstone.dot");
	let mut message = imported_message(
		"legacy-1",
		ChatMessageAuthor::Product,
		"product",
		1,
		ChatMessageBody::Text { text: "hi".into() },
	);
	message.unread = true;
	let imported = imported_room(&ctx, ROOM, vec![message]);
	assert_eq!(
		block_on(store.import_product_room(imported.clone())),
		Ok(ChatImportOutcome::Imported)
	);
	assert_eq!(
		block_on(store.legacy_room_ownership(&ctx.product_id, ROOM)),
		Ok(LegacyRoomOwnership::Imported)
	);
	let projection = block_on(store.badge_projection()).unwrap();
	assert_eq!(projection.total, 1);
	assert_eq!(projection.rooms.len(), 1);
	assert_eq!(projection.rooms[0].contribution, 1);

	let conn = rusqlite::Connection::open(&path).unwrap();
	let (unread, contribution): (i64, i64) = conn
		.query_row(
			"SELECT unread_messages, contribution FROM chat_badge_contributions WHERE product_id = ?1 AND room_id = ?2",
			params![ctx.product_id.as_str(), ROOM],
			|row| Ok((row.get(0)?, row.get(1)?)),
		)
		.unwrap();
	assert_eq!((unread, contribution), (1, 1));
	let owner: String = conn
		.query_row(
			"SELECT owner FROM chat_legacy_room_ownership WHERE product_id = ?1 AND room_id = ?2",
			params![ctx.product_id.as_str(), ROOM],
			|row| row.get(0),
		)
		.unwrap();
	assert_eq!(owner, "rust");

	// Deleting removes the room and its badge contribution, while the import
	// marker keeps the ownership as Rust so the legacy rows stay ignored.
	assert!(block_on(store.delete_room(&ctx.product_id, ROOM)).unwrap());
	assert_eq!(block_on(store.badge_projection()).unwrap().total, 0);
	let badges: i64 = conn
		.query_row(
			"SELECT COUNT(*) FROM chat_badge_contributions WHERE product_id = ?1 AND room_id = ?2",
			params![ctx.product_id.as_str(), ROOM],
			|row| row.get(0),
		)
		.unwrap();
	assert_eq!(badges, 0);
	let (owner, imported_count): (String, i64) = conn
		.query_row(
			"SELECT o.owner, (SELECT COUNT(*) FROM chat_imported_rooms i WHERE i.product_id = o.product_id AND i.room_id = o.room_id) FROM chat_legacy_room_ownership o WHERE o.product_id = ?1 AND o.room_id = ?2",
			params![ctx.product_id.as_str(), ROOM],
			|row| Ok((row.get(0)?, row.get(1)?)),
		)
		.unwrap();
	assert_eq!((owner.as_str(), imported_count), ("rust", 1));
	assert_eq!(
		block_on(store.legacy_room_ownership(&ctx.product_id, ROOM)),
		Ok(LegacyRoomOwnership::Imported)
	);
	assert_eq!(
		block_on(store.import_product_room(imported)),
		Ok(ChatImportOutcome::AlreadyImported)
	);
	assert!(room(&store, &ctx, ROOM).is_none());
}
