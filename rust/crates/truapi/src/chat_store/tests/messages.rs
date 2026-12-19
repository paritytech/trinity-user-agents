//! Message history, feed transactions and user actions.

use super::{
	Arc, ChatCustomBody, ChatCustomMessage, ChatFeedOutcome, ChatFeedUpdate, ChatFile,
	ChatIconChange, ChatMessageAuthor, ChatMessageBody, ChatMessageContent, ChatMessageStatus,
	ChatPlatform, ChatReactionSummary, ChatRoomBadge, ChatRoomConfig, ChatRoomMetadata,
	ChatRoomRegistrationStatus, ChatStoreError, GenericError, HostChatPostMessageError,
	HostChatPostMessageRequest, HostChatSetRoomMetadataRequest, HostChatSetRoomPreviewRequest,
	HostChatUpdateFeedError, HostChatUpdateFeedRequest, Mutex, NativeChatStore, ProductId, ROOM,
	block_on, chat_store_badge_projection, create_room, deleted, edited, messages, new_message,
	new_reply, open_store, placed, product_ctx, removed, replaced, room, room_preview, stored_id,
	update,
};

#[test]
fn post_and_user_messages_keep_author_body_and_identity() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("post.dot");
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();

	let posted = block_on(ChatPlatform::post_chat_message(
		&store,
		&ctx,
		HostChatPostMessageRequest {
			room_id: ROOM.into(),
			payload: ChatMessageContent::Text { text: "hello".into() },
			alt: None,
		},
	))
	.unwrap();
	assert!(!posted.message_id.is_empty());
	let custom = block_on(ChatPlatform::post_chat_message(
		&store,
		&ctx,
		HostChatPostMessageRequest {
			room_id: ROOM.into(),
			payload: ChatMessageContent::Custom(ChatCustomMessage {
				message_type: "card".into(),
				payload: vec![9, 8],
			}),
			alt: Some("a card".into()),
		},
	))
	.unwrap();
	let unsupported = block_on(ChatPlatform::post_chat_message(
		&store,
		&ctx,
		HostChatPostMessageRequest {
			room_id: ROOM.into(),
			payload: ChatMessageContent::File(ChatFile {
				url: "https://example.invalid/file.bin".into(),
				file_name: "file.bin".into(),
				mime_type: "application/octet-stream".into(),
				size_bytes: 1,
				text: None,
			}),
			alt: None,
		},
	));
	assert_eq!(
		unsupported,
		Err(HostChatPostMessageError::Unknown {
			reason: "this host cannot store a file message".into(),
		})
	);
	assert!(matches!(
		block_on(ChatPlatform::post_chat_message(
			&store,
			&ctx,
			HostChatPostMessageRequest {
				room_id: "missing".into(),
				payload: ChatMessageContent::Text { text: "x".into() },
				alt: None,
			},
		)),
		Err(HostChatPostMessageError::Unknown { .. })
	));

	let user = block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("u1".into()),
		ChatMessageBody::Text { text: "mine".into() },
		Some(posted.message_id.clone()),
		Some(42),
	))
	.map(|sent| sent.message)
	.unwrap();
	assert_eq!(user.stored_id, "u1");
	assert_eq!(user.message_id, "u1");
	assert_eq!(user.author, ChatMessageAuthor::User);
	assert_eq!(user.timestamp, 42);
	assert_eq!(user.reply_to.as_deref(), Some(posted.message_id.as_str()));
	assert!(!user.unread);
	assert!(matches!(
		block_on(store.append_user_message(
			&ctx.product_id,
			ROOM,
			Some("u1".into()),
			ChatMessageBody::Text { text: "duplicate".into() },
			None,
			None,
		))
		.map(|sent| sent.message),
		Err(ChatStoreError::InvalidData { .. })
	));

	let all = messages(&store, &ctx, ROOM);
	assert_eq!(all.len(), 3);
	assert_eq!(all[0].stored_id, posted.message_id);
	assert_eq!(all[0].message_id, posted.message_id);
	assert_eq!(all[0].author, ChatMessageAuthor::Product);
	assert_eq!(all[0].body, ChatMessageBody::Text { text: "hello".into() });
	assert_eq!(all[0].order, 1);
	assert!(all[0].unread);
	assert_eq!(all[1].stored_id, custom.message_id);
	assert_eq!(
		all[1].body,
		ChatMessageBody::Custom {
			message: ChatCustomBody { message_type: "card".into(), payload: vec![9, 8] },
			alt: Some("a card".into()),
		}
	);
	assert_eq!(all[2].stored_id, "u1");
	assert_eq!(all[2].order, 3);
	assert!(all.iter().all(|message| message.room_id == ROOM));
}

#[test]
fn feed_replies_edits_replacements_reactions_status_and_delete() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("feed.dot");
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();

	// New messages are stored under the pushed id and ordered by arrival.
	assert_eq!(
		update(&store, &ctx, ROOM, new_message("m1", "product", "one")),
		Ok(ChatFeedOutcome::Applied)
	);
	let first_stored = stored_id(&ctx, ROOM, "m1");
	assert_eq!(
		update(&store, &ctx, ROOM, new_reply("m2", "two", "m1")),
		Ok(ChatFeedOutcome::Applied)
	);
	let second_stored = stored_id(&ctx, ROOM, "m2");
	assert_eq!(
		update(&store, &ctx, ROOM, new_reply("m3", "three", "gone")),
		Ok(ChatFeedOutcome::Applied)
	);
	assert_eq!(
		update(&store, &ctx, ROOM, new_message("m1", "product", "duplicate")),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::DuplicateMessage })
	);
	assert_eq!(
		update(&store, &ctx, ROOM, new_message("u1", "user", "as user")),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::NotOwner })
	);

	let all = messages(&store, &ctx, ROOM);
	assert_eq!(all.len(), 3);
	assert_eq!(all[0].stored_id, first_stored);
	assert_eq!(all[0].message_id, "m1");
	assert_eq!(all[0].author, ChatMessageAuthor::Product);
	assert!(all[0].unread);
	assert_eq!(all[1].stored_id, second_stored);
	assert_eq!(all[1].reply_to.as_deref(), Some(first_stored.as_str()));
	assert_eq!(all[1].reply_to_message_id.as_deref(), Some("m1"));
	assert_eq!(all[2].reply_to, None, "a reply to a missing message is stored without one");

	// Edits replace the body, keep the reply, mark edited and keep exactly the
	// replaced body as the earlier revision.
	assert_eq!(
		update(&store, &ctx, ROOM, edited("m2", "two edited", 50)),
		Ok(ChatFeedOutcome::Applied)
	);
	let edited_message = messages(&store, &ctx, ROOM).remove(1);
	assert_eq!(edited_message.body, ChatMessageBody::Text { text: "two edited".into() });
	assert_eq!(edited_message.edited_at, Some(50));
	assert_eq!(edited_message.reply_to.as_deref(), Some(first_stored.as_str()));
	let revision = edited_message.revision.expect("one earlier revision");
	assert_eq!(revision.body, ChatMessageBody::Text { text: "two".into() });
	assert_eq!(revision.edited_at, None);

	assert_eq!(
		update(&store, &ctx, ROOM, edited("m2", "two again", 60)),
		Ok(ChatFeedOutcome::Applied)
	);
	let edited_again = messages(&store, &ctx, ROOM).remove(1);
	assert_eq!(edited_again.body, ChatMessageBody::Text { text: "two again".into() });
	assert_eq!(edited_again.edited_at, Some(60));
	let revision = edited_again.revision.expect("one earlier revision");
	assert_eq!(revision.body, ChatMessageBody::Text { text: "two edited".into() });
	assert_eq!(revision.edited_at, Some(50));

	// Replace changes the body and reply in place, keeps the edit mark and keeps
	// the earlier revision. This is the edit-then-replace display.
	assert_eq!(
		update(&store, &ctx, ROOM, replaced("m2", "two replaced", Some("m3"))),
		Ok(ChatFeedOutcome::Applied)
	);
	let replaced_message = messages(&store, &ctx, ROOM).remove(1);
	assert_eq!(replaced_message.stored_id, second_stored);
	assert_eq!(replaced_message.order, 2);
	assert_eq!(replaced_message.body, ChatMessageBody::Text { text: "two replaced".into() });
	assert_eq!(replaced_message.edited_at, Some(60));
	assert_eq!(replaced_message.reply_to, Some(stored_id(&ctx, ROOM, "m3")));
	let revision = replaced_message.revision.expect("one earlier revision");
	assert_eq!(revision.body, ChatMessageBody::Text { text: "two edited".into() });
	assert_eq!(revision.edited_at, Some(50));

	let user = block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("u1".into()),
		ChatMessageBody::Text { text: "mine".into() },
		None,
		None,
	))
	.map(|sent| sent.message)
	.unwrap();
	assert_eq!(user.author, ChatMessageAuthor::User);
	assert_eq!(
		update(&store, &ctx, ROOM, edited("m2", "by product", 1)),
		Ok(ChatFeedOutcome::Applied)
	);
	assert_eq!(
		update(&store, &ctx, ROOM, deleted("u1")),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::NotOwner })
	);
	assert_eq!(
		update(&store, &ctx, ROOM, edited("u1", "by product", 1)),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::NotOwner })
	);
	assert_eq!(
		update(&store, &ctx, ROOM, edited("nope", "x", 1)),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownMessage })
	);

	// A status change applies to a user message and leaves a product message
	// accepted without a write.
	assert_eq!(
		update(
			&store,
			&ctx,
			ROOM,
			ChatFeedUpdate::StatusChanged {
				message_id: "u1".into(),
				status: ChatMessageStatus::Read,
			},
		),
		Ok(ChatFeedOutcome::Applied)
	);
	let user_message = messages(&store, &ctx, ROOM)
		.into_iter()
		.find(|message| message.stored_id == "u1")
		.expect("the user message is stored");
	assert_eq!(user_message.status, ChatMessageStatus::Read);
	assert_eq!(
		update(
			&store,
			&ctx,
			ROOM,
			ChatFeedUpdate::StatusChanged {
				message_id: "m1".into(),
				status: ChatMessageStatus::Read,
			},
		),
		Ok(ChatFeedOutcome::Applied)
	);
	assert_eq!(
		update(
			&store,
			&ctx,
			ROOM,
			ChatFeedUpdate::StatusChanged {
				message_id: "nope".into(),
				status: ChatMessageStatus::Read,
			},
		),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownMessage })
	);

	// Reactions keep every participant, not only the product origin.
	assert_eq!(
		update(&store, &ctx, ROOM, placed("m1", "contact", "👍")),
		Ok(ChatFeedOutcome::Applied)
	);
	assert_eq!(
		update(&store, &ctx, ROOM, placed("m1", "contact", "👍")),
		Ok(ChatFeedOutcome::Applied),
		"placing the same reaction again is accepted"
	);
	assert_eq!(
		update(&store, &ctx, ROOM, placed("m1", "product", "👍")),
		Ok(ChatFeedOutcome::Applied)
	);
	assert_eq!(
		update(&store, &ctx, ROOM, placed("m1", "user", "👍")),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::NotOwner })
	);
	let reacted = messages(&store, &ctx, ROOM).remove(0);
	assert_eq!(
		reacted.reactions,
		vec![ChatReactionSummary {
			emoji: "👍".into(),
			count: 2,
			reacted_by_user: false,
			unseen: true,
		}]
	);
	assert_eq!(
		update(&store, &ctx, ROOM, removed("m1", "contact", "👍")),
		Ok(ChatFeedOutcome::Applied)
	);
	let after_remove = messages(&store, &ctx, ROOM).remove(0);
	assert_eq!(after_remove.reactions[0].count, 1);
	assert_eq!(
		update(&store, &ctx, ROOM, removed("m1", "contact", "👍")),
		Ok(ChatFeedOutcome::Applied),
		"removing an absent reaction is accepted and changes nothing"
	);
	assert_eq!(
		update(&store, &ctx, ROOM, placed("nope", "contact", "👍")),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownMessage })
	);

	// Delete removes the message with its reactions and revision, and the
	// newest message summary moves to the message that is left.
	let before_delete = block_on(store.commit_revision()).unwrap();
	assert_eq!(update(&store, &ctx, ROOM, deleted("m2")), Ok(ChatFeedOutcome::Applied));
	let after_delete = block_on(store.commit_revision()).unwrap();
	assert!(after_delete > before_delete);
	assert_eq!(
		update(&store, &ctx, ROOM, deleted("m2")),
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownMessage })
	);
	let remaining = messages(&store, &ctx, ROOM);
	assert_eq!(remaining.len(), 3);
	assert!(remaining.iter().all(|message| message.message_id != "m2"));
	let summary = room(&store, &ctx, ROOM).unwrap();
	assert_eq!(summary.last_message.unwrap().message_id, "u1");
	assert_eq!(summary.last_message_stored_id.as_deref(), Some("u1"));
}

#[test]
fn a_product_sourced_room_shows_updates_without_storing_them() {
	let (_dir, path, store) = open_store();
	let ctx = product_ctx("source.dot");
	let config = ChatRoomConfig { product_source: true, reaction_details: false };
	create_room(&store, &ctx, ROOM, config).unwrap();
	let before = block_on(store.commit_revision()).unwrap();
	assert_eq!(
		update(&store, &ctx, ROOM, new_message("m1", "product", "shown only")),
		Ok(ChatFeedOutcome::Applied)
	);
	assert!(messages(&store, &ctx, ROOM).is_empty());
	assert_eq!(block_on(store.commit_revision()).unwrap(), before);
	let badge = || chat_store_badge_projection(path.to_string_lossy().into_owned()).unwrap().total;
	assert_eq!(badge(), 0, "a live update alone contributes nothing to the notification badge");
	for count in [1, 0] {
		block_on(ChatPlatform::set_chat_room_preview(
			&store,
			&ctx,
			HostChatSetRoomPreviewRequest {
				room_id: ROOM.into(),
				preview: room_preview(Some(ChatRoomBadge::UnreadCount { count })),
			},
		))
		.unwrap();
		assert_eq!(badge(), u64::from(count), "the product supplies the count after reading");
	}
}

#[test]
fn concurrent_new_messages_with_one_id_store_one() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("race.dot");
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	let request = || HostChatUpdateFeedRequest {
		room_id: ROOM.into(),
		update: new_message("same", "product", "one"),
	};
	let (first, second) = block_on(futures::future::join(
		store.update_feed_atomic(&ctx, request()),
		store.update_feed_atomic(&ctx, request()),
	));
	let outcomes = [first, second];
	let applied = outcomes
		.iter()
		.filter(|outcome| **outcome == Ok(ChatFeedOutcome::Applied))
		.count();
	let duplicate = outcomes
		.iter()
		.filter(|outcome| {
			**outcome ==
				Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::DuplicateMessage })
		})
		.count();
	assert_eq!((applied, duplicate), (1, 1), "{outcomes:?}");
	assert_eq!(messages(&store, &ctx, ROOM).len(), 1);
	assert_eq!(block_on(store.commit_revision()).unwrap(), 2);
}

#[test]
fn a_failed_write_rolls_back_the_whole_transaction() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("rollback.dot");
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	update(&store, &ctx, ROOM, new_message("m1", "product", "keep")).unwrap();
	let before = block_on(store.commit_revision()).unwrap();

	block_on(store.shared.db.write(|tx| {
		tx.execute(
			"CREATE TRIGGER reject_reaction BEFORE INSERT ON chat_message_reactions BEGIN SELECT RAISE(ABORT, 'injected reaction failure'); END",
			[],
		)?;
		Ok(())
	}))
	.unwrap();
	let failed = update(&store, &ctx, ROOM, placed("m1", "contact", "👍"));
	assert!(failed.is_err(), "{failed:?}");
	assert_eq!(messages(&store, &ctx, ROOM)[0].reactions, Vec::new());
	assert_eq!(block_on(store.commit_revision()).unwrap(), before);
}

#[test]
fn a_failed_delete_rolls_back_the_message_and_its_reactions() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("rollback-delete.dot");
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	update(&store, &ctx, ROOM, new_message("m1", "product", "keep")).unwrap();
	update(&store, &ctx, ROOM, placed("m1", "contact", "👍")).unwrap();
	block_on(store.shared.db.write(|tx| {
		tx.execute(
			"CREATE TRIGGER reject_message_delete BEFORE DELETE ON chat_messages BEGIN SELECT RAISE(ABORT, 'injected delete failure'); END",
			[],
		)?;
		Ok(())
	}))
	.unwrap();
	let before = block_on(store.commit_revision()).unwrap();
	let failed = update(&store, &ctx, ROOM, deleted("m1"));
	assert!(failed.is_err(), "{failed:?}");
	let all = messages(&store, &ctx, ROOM);
	assert_eq!(all.len(), 1);
	assert_eq!(all[0].reactions.len(), 1);
	assert_eq!(block_on(store.commit_revision()).unwrap(), before);
}

#[test]
fn product_room_boundaries_are_explicit() {
	let (_dir, _path, store) = open_store();
	let first = product_ctx("first.dot");
	let second = product_ctx("second.dot");
	create_room(&store, &first, ROOM, ChatRoomConfig::default()).unwrap();
	create_room(&store, &second, ROOM, ChatRoomConfig::default()).unwrap();
	update(&store, &first, ROOM, new_message("m1", "product", "first")).unwrap();
	update(&store, &second, ROOM, new_message("m1", "product", "second")).unwrap();

	let first_messages = messages(&store, &first, ROOM);
	let second_messages = messages(&store, &second, ROOM);
	assert_eq!(first_messages.len(), 1);
	assert_eq!(second_messages.len(), 1);
	assert_ne!(first_messages[0].stored_id, second_messages[0].stored_id);
	assert_eq!(first_messages[0].message_id, "m1");
	assert_eq!(second_messages[0].message_id, "m1");

	// Another product cannot read, change or delete this room.
	assert!(messages(&store, &second, "only-first").is_empty());
	assert_eq!(room(&store, &second, "only-first"), None);
	assert_eq!(
		create_room(&store, &first, "only-first", ChatRoomConfig::default()),
		Ok(ChatRoomRegistrationStatus::New)
	);
	assert!(matches!(
		block_on(ChatPlatform::set_chat_room_metadata(
			&store,
			&second,
			HostChatSetRoomMetadataRequest {
				room_id: "only-first".into(),
				metadata: ChatRoomMetadata {
					name: "hijack".into(),
					description: None,
					icon: ChatIconChange::Keep,
					placeholder: None,
				},
			},
		)),
		Err(GenericError { .. })
	));
	assert_eq!(room(&store, &first, "only-first").unwrap().name, "only-first");
	assert_eq!(room(&store, &second, "only-first"), None);

	assert_eq!(block_on(store.list_rooms(&first.product_id)).unwrap().len(), 2);
	assert_eq!(block_on(store.list_rooms(&second.product_id)).unwrap().len(), 1);
	assert_eq!(block_on(store.list_rooms(&ProductId::for_test("third.dot"))).unwrap().len(), 0);

	// A room id that looks like an extension chat is still only a product
	// room when an explicit room exists for the product.
	let prefixed = "ChatExtension:first.dot:lobby";
	assert_eq!(room(&store, &first, prefixed), None);
	assert_eq!(block_on(store.room(&first.product_id, prefixed)).unwrap(), None);
}

#[test]
fn room_and_message_separators_do_not_alias_and_visible_ids_are_unique() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("example.dot");
	for (room_id, id) in [("a", "b/c"), ("a/b", "c")] {
		create_room(&store, &ctx, room_id, ChatRoomConfig::default()).unwrap();
		assert_eq!(
			update(&store, &ctx, room_id, new_message(id, "product", "body")),
			Ok(ChatFeedOutcome::Applied)
		);
		let pushed = &messages(&store, &ctx, room_id)[0];
		assert_eq!(pushed.message_id, id);
		assert_eq!(
			update(&store, &ctx, room_id, deleted(&pushed.stored_id)),
			Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownMessage })
		);
		assert!(
			matches!(
				block_on(store.append_user_message(
					&ctx.product_id,
					room_id,
					Some(id.into()),
					ChatMessageBody::Text { text: "duplicate".into() },
					None,
					None
				))
				.map(|sent| sent.message),
				Err(ChatStoreError::InvalidData { .. })
			),
			"a host id cannot shadow a product id"
		);
	}
}

#[test]
fn marking_reactions_or_visible_messages_does_not_clear_unseen_neighbours() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("example.dot");
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	for id in ["off-screen", "visible"] {
		update(&store, &ctx, ROOM, new_message(id, "product", "body")).unwrap();
	}
	update(&store, &ctx, ROOM, placed("visible", "someone", "👍")).unwrap();
	let native = NativeChatStore { store: Arc::new(store), revisions: Mutex::default() };
	let seen = block_on(native.mark_messages_seen(
		ctx.product_id.clone(),
		ROOM.into(),
		vec![],
		vec!["visible".into()],
	))
	.unwrap();
	assert_eq!((seen.messages, seen.reactions), (0, 1));
	let seen = block_on(native.mark_messages_seen(
		ctx.product_id.clone(),
		ROOM.into(),
		vec!["visible".into(), "deleted".into()],
		vec![],
	))
	.unwrap();
	assert_eq!((seen.messages, seen.reactions), (1, 0));
	assert_eq!(
		messages(&native.store, &ctx, ROOM)
			.iter()
			.map(|row| row.unread)
			.collect::<Vec<_>>(),
		[true, false]
	);
}

#[test]
fn the_user_edits_their_text_and_places_and_removes_a_reaction() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("actions.dot");
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("user-1".into()),
		ChatMessageBody::Text { text: "first".into() },
		None,
		Some(100),
	))
	.map(|sent| sent.message)
	.unwrap();

	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "user-1", "👍")).unwrap();
	block_on(store.place_user_reaction(&ctx.product_id, ROOM, "user-1", "👍")).unwrap();
	let reacted = &messages(&store, &ctx, ROOM)[0];
	assert_eq!(reacted.reactions.len(), 1);
	assert_eq!(reacted.reactions[0].count, 1);
	assert!(reacted.reactions[0].reacted_by_user);
	assert!(!reacted.reactions[0].unseen);

	let edited = block_on(store.edit_user_message(
		&ctx.product_id,
		ROOM,
		"user-1",
		ChatMessageBody::Text { text: "second".into() },
		Some(200),
	))
	.unwrap();
	assert_eq!(edited.body, ChatMessageBody::Text { text: "second".into() });
	assert_eq!(edited.edited_at, Some(200));
	let revision = edited.revision.expect("an edit keeps the replaced body");
	assert_eq!(revision.body, ChatMessageBody::Text { text: "first".into() });

	block_on(store.remove_user_reaction(&ctx.product_id, ROOM, "user-1", "👍")).unwrap();
	let plain = &messages(&store, &ctx, ROOM)[0];
	assert!(plain.reactions.is_empty());

	// A product message cannot be edited by the host user action.
	assert_eq!(
		update(&store, &ctx, ROOM, new_message("p1", "product", "from product")),
		Ok(ChatFeedOutcome::Applied)
	);
	let error = block_on(store.edit_user_message(
		&ctx.product_id,
		ROOM,
		"p1",
		ChatMessageBody::Text { text: "nope".into() },
		None,
	))
	.unwrap_err();
	assert!(matches!(error, ChatStoreError::InvalidData { .. }), "{error:?}");
}
