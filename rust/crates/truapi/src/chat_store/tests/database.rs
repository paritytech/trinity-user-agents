//! Revisions, persistence and read-only checks.

use super::{
	Arc, CHAT_SCHEMA_VERSION, ChatFeedOutcome, ChatIconChange, ChatMessageBody, ChatMessageContent,
	ChatPlatform, ChatRoomBadge, ChatRoomConfig, ChatRoomMetadata, ChatRoomRegistrationStatus,
	ChatStoreError, ChatStoreStatus, Connection, HostChatPostMessageRequest,
	HostChatSetRoomMetadataRequest, HostChatSetRoomPreviewRequest, ImageSource, Mutex,
	NativeChatBadgeKind, NativeChatRevisionObserver, NativeChatStore, ROOM, SqliteChatStore,
	block_on, chat_store_badge_projection, check_chat_store, create_room, edited,
	encode_chat_room_preview, imported_room, messages, mpsc, new_message, new_reply,
	open_chat_store, open_store, params, placed, product_ctx, room, room_preview, update,
};

#[test]
fn revisions_cover_import_unread_changes_and_deletion_without_replaying_a_burst() {
	use crate::test_support::next;

	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("example.dot");
	let mut revisions = store.observe_revisions();
	assert_eq!(next(&mut revisions).unwrap().unwrap(), 0);
	let rollback = block_on(store.write(|conn| {
		crate::chat_store::database::bump_revision(conn)?;
		Err::<(), _>(ChatStoreError::UnknownRoom)
	}));
	assert_eq!(rollback, Err(ChatStoreError::UnknownRoom));
	block_on(store.import_product_room(imported_room(&ctx, ROOM, vec![]))).unwrap();
	assert_eq!(next(&mut revisions).unwrap().unwrap(), 1);
	for id in ["first", "second"] {
		update(&store, &ctx, ROOM, new_message(id, "product", "body")).unwrap();
	}
	assert_eq!(next(&mut revisions).unwrap().unwrap(), 3);
	assert_eq!(block_on(store.badge_projection()).unwrap().total, 2);
	block_on(store.mark_room_seen(&ctx.product_id, ROOM, None)).unwrap();
	assert_eq!(next(&mut revisions).unwrap().unwrap(), 4);
	assert_eq!(block_on(store.badge_projection()).unwrap().total, 0);
	block_on(store.delete_room(&ctx.product_id, ROOM)).unwrap();
	assert_eq!(next(&mut revisions).unwrap().unwrap(), 5);
}

struct RevisionReader(mpsc::UnboundedSender<Result<u64, ChatStoreError>>);

impl NativeChatRevisionObserver for RevisionReader {
	fn on_revision(&self, revision: u64) {
		self.0.unbounded_send(Ok(revision)).unwrap();
	}

	fn on_complete(&self) {
		self.0.close_channel();
	}

	fn on_error(&self, error: ChatStoreError) {
		self.0.unbounded_send(Err(error)).unwrap();
	}
}

#[test]
fn native_readers_share_one_watch_until_cancelled_and_reopen_from_disk() {
	use crate::test_support::{next, wait_until};

	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("chat.sqlite3").to_string_lossy().into_owned();
	let store = open_chat_store(path.clone()).unwrap();
	let ctx = product_ctx("example.dot");
	let (first, mut list) = mpsc::unbounded();
	let (second, mut feed) = mpsc::unbounded();
	let subscription = store.observe_revisions(Arc::new(RevisionReader(first))).unwrap();
	assert_eq!(next(&mut list), Some(Ok(0)));
	let watch = store.revisions.lock().unwrap().clone();
	let other = store.observe_revisions(Arc::new(RevisionReader(second))).unwrap();
	assert!(watch.ptr_eq(&store.revisions.lock().unwrap()), "both readers share the query");
	create_room(&store.store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	assert_eq!(next(&mut list), Some(Ok(1)));
	let initial = next(&mut feed);
	let latest = if initial == Some(Ok(0)) { next(&mut feed) } else { initial };
	assert_eq!(latest, Some(Ok(1)));
	subscription.cancel();
	assert_eq!(next(&mut list), None);
	block_on(store.store.delete_room(&ctx.product_id, ROOM)).unwrap();
	assert_eq!(next(&mut feed), Some(Ok(2)));
	drop(other);
	wait_until(|| watch.upgrade().is_none(), "the last reader must release the watch");
	block_on(store.close_database()).unwrap();
	let reopened = open_chat_store(path).unwrap();
	let (sender, mut updates) = mpsc::unbounded();
	let _subscription = reopened.observe_revisions(Arc::new(RevisionReader(sender))).unwrap();
	assert_eq!(next(&mut updates), Some(Ok(2)));
	block_on(reopened.close_database()).unwrap();
	assert_eq!(next(&mut updates), None);
}

#[test]
fn a_new_reader_does_not_inherit_a_failed_revision_query() {
	use crate::test_support::next;

	let (_dir, _path, store) = open_store();
	let native = NativeChatStore { store: Arc::new(store), revisions: Mutex::default() };
	let (sender, mut updates) = mpsc::unbounded();
	let _subscription = native.observe_revisions(Arc::new(RevisionReader(sender))).unwrap();
	assert_eq!(next(&mut updates), Some(Ok(0)));
	let _previous = native.revisions.lock().unwrap().upgrade().unwrap();
	block_on(native.store.write(|conn| Ok(conn.execute("DELETE FROM chat_meta", [])?))).unwrap();
	assert!(matches!(next(&mut updates), Some(Err(ChatStoreError::Database { .. }))));
	assert_eq!(next(&mut updates), None);
	block_on(
		native
			.store
			.write(|conn| Ok(conn.execute("INSERT INTO chat_meta VALUES (1, 1, 0)", [])?)),
	)
	.unwrap();
	let (reader, mut fresh) = mpsc::unbounded();
	let _fresh = native.observe_revisions(Arc::new(RevisionReader(reader))).unwrap();
	assert_eq!(next(&mut fresh), Some(Ok(1)));
}

#[test]
fn reopening_the_file_preserves_rooms_messages_and_revisions() {
	let (dir, path, store) = open_store();
	let ctx = product_ctx("reopen.dot");
	let config = ChatRoomConfig::default();
	create_room(&store, &ctx, ROOM, config.clone()).unwrap();
	let preview_value = room_preview(Some(ChatRoomBadge::UnreadCount { count: 2 }));
	let preview_bytes = encode_chat_room_preview(preview_value.clone());
	block_on(ChatPlatform::set_chat_room_preview(
		&store,
		&ctx,
		HostChatSetRoomPreviewRequest { room_id: ROOM.into(), preview: preview_value },
	))
	.unwrap();
	block_on(ChatPlatform::set_chat_room_metadata(
		&store,
		&ctx,
		HostChatSetRoomMetadataRequest {
			room_id: ROOM.into(),
			metadata: ChatRoomMetadata {
				name: "Kept".into(),
				description: Some("description".into()),
				icon: ChatIconChange::Keep,
				placeholder: Some("placeholder".into()),
			},
		},
	))
	.unwrap();
	update(&store, &ctx, ROOM, new_message("m1", "product", "one")).unwrap();
	update(&store, &ctx, ROOM, edited("m1", "edited", 5)).unwrap();
	update(&store, &ctx, ROOM, placed("m1", "contact", "👍")).unwrap();
	block_on(ChatPlatform::set_chat_room_preview(
		&store,
		&ctx,
		HostChatSetRoomPreviewRequest {
			room_id: ROOM.into(),
			preview: room_preview(Some(ChatRoomBadge::UnreadCount { count: 5 })),
		},
	))
	.unwrap();
	let revision = block_on(store.commit_revision()).unwrap();
	let before = room(&store, &ctx, ROOM).unwrap();
	let before_messages = messages(&store, &ctx, ROOM);
	assert_eq!(before.config, config);
	assert_eq!(before.config_generation, 0);
	assert_eq!(
		before.stored_preview,
		Some(encode_chat_room_preview(room_preview(Some(ChatRoomBadge::UnreadCount { count: 5 }))))
	);
	let _ = preview_bytes;

	block_on(store.close()).unwrap();
	let reopened = block_on(SqliteChatStore::open(&path)).unwrap();
	assert_eq!(block_on(reopened.commit_revision()).unwrap(), revision);
	let after = room(&reopened, &ctx, ROOM).unwrap();
	assert_eq!(after, before);
	let after_messages = messages(&reopened, &ctx, ROOM);
	assert_eq!(after_messages, before_messages);
	assert_eq!(
		after_messages[0].revision.as_ref().unwrap().body,
		ChatMessageBody::Text { text: "one".into() }
	);
	assert_eq!(after_messages[0].reactions[0].count, 1);

	// The feed sees the stored message after reopen: an edit applies, and a
	// reconnect to the same file sees the new body.
	assert_eq!(
		update(&reopened, &ctx, ROOM, edited("m1", "after reopen", 9)),
		Ok(ChatFeedOutcome::Applied)
	);
	assert_eq!(
		messages(&reopened, &ctx, ROOM)[0].body,
		ChatMessageBody::Text { text: "after reopen".into() }
	);
	drop(dir);
}

#[test]
fn a_host_stored_conversation_round_trips_without_duplicate_replies() {
	let (_dir, path, store) = open_store();
	let ctx = product_ctx("conversation.dot");
	assert_eq!(
		create_room(&store, &ctx, ROOM, ChatRoomConfig::default()),
		Ok(ChatRoomRegistrationStatus::New)
	);
	let posted = block_on(ChatPlatform::post_chat_message(
		&store,
		&ctx,
		HostChatPostMessageRequest {
			room_id: ROOM.into(),
			payload: ChatMessageContent::Text { text: "welcome".into() },
			alt: None,
		},
	))
	.unwrap();
	// The user's reply is stored once under the host id the host sends to the
	// worker, so a retried write cannot produce a second action.
	let reply_body = ChatMessageBody::Text { text: "hello back".into() };
	let user = block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("u1".into()),
		reply_body.clone(),
		None,
		Some(10),
	))
	.map(|sent| sent.message)
	.unwrap();
	assert_eq!(user.message_id, "u1");
	let retried = block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("u1".into()),
		reply_body,
		None,
		Some(10),
	))
	.map(|sent| sent.message);
	assert!(matches!(retried, Err(ChatStoreError::InvalidData { .. })));
	// The worker answers the one reply with a product message.
	assert_eq!(
		update(&store, &ctx, ROOM, new_reply("answer", "on it", "u1")),
		Ok(ChatFeedOutcome::Applied)
	);
	let expected = messages(&store, &ctx, ROOM);
	assert_eq!(
		expected.iter().map(|message| message.message_id.clone()).collect::<Vec<_>>(),
		vec![posted.message_id.clone(), "u1".into(), "answer".into()]
	);
	assert_eq!(expected[2].reply_to_message_id.as_deref(), Some("u1"));

	// Restart: the same three messages return in the same order, and neither
	// the create nor the stored reply appends anything new.
	block_on(store.close()).unwrap();
	let reopened = block_on(SqliteChatStore::open(&path)).unwrap();
	assert_eq!(
		create_room(&reopened, &ctx, ROOM, ChatRoomConfig::default()),
		Ok(ChatRoomRegistrationStatus::Exists)
	);
	assert_eq!(messages(&reopened, &ctx, ROOM), expected);
	let retried_after_restart = block_on(reopened.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("u1".into()),
		ChatMessageBody::Text { text: "hello back".into() },
		None,
		Some(10),
	))
	.map(|sent| sent.message);
	assert!(matches!(retried_after_restart, Err(ChatStoreError::InvalidData { .. })));
	assert_eq!(messages(&reopened, &ctx, ROOM).len(), 3);
}

#[test]
fn a_second_store_sees_commits_and_commit_revision() {
	let (_dir, path, first) = open_store();
	let ctx = product_ctx("concurrent.dot");
	create_room(&first, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	let revision = block_on(first.commit_revision()).unwrap();
	let second = block_on(SqliteChatStore::open(&path)).unwrap();
	assert_eq!(block_on(second.commit_revision()).unwrap(), revision);
	assert_eq!(block_on(second.list_rooms(&ctx.product_id)).unwrap().len(), 1);

	let message = block_on(second.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("u1".into()),
		ChatMessageBody::Text { text: "from the second opener".into() },
		None,
		None,
	))
	.map(|sent| sent.message)
	.unwrap();
	assert_eq!(message.stored_id, "u1");
	let after = block_on(first.commit_revision()).unwrap();
	assert!(after > revision);
	assert!(messages(&first, &ctx, ROOM).iter().any(|message| message.stored_id == "u1"));
}

#[test]
fn seen_search_summaries_and_badges() {
	let (dir, path, store) = open_store();
	let ctx = product_ctx("summary.dot");
	create_room(&store, &ctx, ROOM, ChatRoomConfig::default()).unwrap();
	create_room(&store, &ctx, "quiet", ChatRoomConfig::default()).unwrap();

	update(&store, &ctx, ROOM, new_message("m1", "product", "alpha beta")).unwrap();
	update(&store, &ctx, ROOM, new_message("m2", "product", "second")).unwrap();
	update(&store, &ctx, ROOM, placed("m1", "contact", "👍")).unwrap();
	block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("u1".into()),
		ChatMessageBody::Text { text: "my reply".into() },
		None,
		None,
	))
	.map(|sent| sent.message)
	.unwrap();
	let summary = room(&store, &ctx, ROOM).unwrap();
	assert_eq!(summary.unseen_count, 2);
	assert!(summary.unseen_reaction);
	assert_eq!(summary.last_message.as_ref().unwrap().message_id, "u1");
	assert_eq!(summary.last_message_order, Some(3));
	assert!(summary.last_message_timestamp.is_some());

	// Search sees text of messages and uses escaped LIKE metacharacters.
	assert_eq!(block_on(store.search_messages(&ctx.product_id, "alpha", 50)).unwrap().len(), 1);
	assert_eq!(block_on(store.search_messages(&ctx.product_id, "%", 50)).unwrap().len(), 0);
	update(&store, &ctx, ROOM, edited("m1", "gamma only", 2)).unwrap();
	assert_eq!(block_on(store.search_messages(&ctx.product_id, "alpha", 50)).unwrap().len(), 0);
	assert_eq!(
		block_on(store.search_messages(&ctx.product_id, "gamma", 50)).unwrap()[0].message_id,
		"m1"
	);

	// Marking seen changes counts and reactions once, and moves the revision.
	let before = block_on(store.commit_revision()).unwrap();
	let seen = block_on(store.mark_room_seen(&ctx.product_id, ROOM, None)).unwrap();
	assert_eq!((seen.messages, seen.reactions), (2, 1));
	assert_eq!(seen.commit_revision, before + 1);
	let summary = room(&store, &ctx, ROOM).unwrap();
	assert_eq!(summary.unseen_count, 0);
	assert!(!summary.unseen_reaction);
	let seen_again = block_on(store.mark_room_seen(&ctx.product_id, ROOM, None)).unwrap();
	assert_eq!((seen_again.messages, seen_again.reactions), (0, 0));
	assert_eq!(seen_again.commit_revision, seen.commit_revision);

	// Badge projection: a declared count replaces the message count, a count
	// of zero adds nothing, an image adds nothing, and default rooms count
	// unread display messages.
	block_on(ChatPlatform::set_chat_room_preview(
		&store,
		&ctx,
		HostChatSetRoomPreviewRequest {
			room_id: ROOM.into(),
			preview: room_preview(Some(ChatRoomBadge::UnreadCount { count: 7 })),
		},
	))
	.unwrap();
	update(&store, &ctx, "quiet", new_message("q1", "product", "unread")).unwrap();
	let projection = chat_store_badge_projection(path.to_string_lossy().into_owned()).unwrap();
	assert_eq!(projection.total, 8);
	let room_projection = projection.rooms.iter().find(|room| room.room_id == ROOM).unwrap();
	assert_eq!(room_projection.badge_kind, NativeChatBadgeKind::UnreadCount);
	assert_eq!(room_projection.contribution, 7);
	let quiet = projection.rooms.iter().find(|room| room.room_id == "quiet").unwrap();
	assert_eq!(quiet.badge_kind, NativeChatBadgeKind::HostDefault);
	assert_eq!(quiet.contribution, 1);

	block_on(ChatPlatform::set_chat_room_preview(
		&store,
		&ctx,
		HostChatSetRoomPreviewRequest {
			room_id: ROOM.into(),
			preview: room_preview(Some(ChatRoomBadge::Image {
				icon: ImageSource::Archive("badge.png".into()),
			})),
		},
	))
	.unwrap();
	let projection = chat_store_badge_projection(path.to_string_lossy().into_owned()).unwrap();
	assert_eq!(projection.total, 1);
	drop(dir);
}

#[test]
fn a_matching_version_does_not_make_an_incomplete_room_schema_usable() {
	for change in [
		r#"ALTER TABLE chat_legacy_room_blocks DROP COLUMN retryable"#,
		r#"DROP VIEW chat_legacy_room_ownership"#,
		r#"DROP VIEW chat_badge_contributions"#,
	] {
		let (_dir, path, store) = open_store();
		block_on(store.close()).unwrap();
		let path = path.to_string_lossy().into_owned();
		let conn = Connection::open(&path).unwrap();
		conn.execute_batch(change).unwrap();
		std::assert_matches!(check_chat_store(path.clone()), Err(ChatStoreError::Database { .. }));
		std::assert_matches!(
			chat_store_badge_projection(path.clone()),
			Err(ChatStoreError::Database { .. })
		);
		assert!(
			matches!(open_chat_store(path), Err(ChatStoreError::Database { .. })),
			"the writer must refuse the file after {change}"
		);
	}
}

#[test]
fn a_newer_chat_file_is_neither_downgraded_nor_reset() {
	let (_dir, path, store) = open_store();
	let ctx = product_ctx("example.dot");
	block_on(store.mark_legacy_room_pending(&ctx.product_id, ROOM)).unwrap();
	block_on(store.close()).unwrap();
	let path = path.to_string_lossy().into_owned();
	let conn = Connection::open(&path).unwrap();
	let newer = CHAT_SCHEMA_VERSION + 1;
	conn.pragma_update(None, "user_version", newer).unwrap();
	assert!(
		matches!(open_chat_store(path.clone()), Err(ChatStoreError::Database { .. })),
		"the app must not write to a newer schema"
	);
	assert_eq!(
		check_chat_store(path.clone()).unwrap(),
		ChatStoreStatus {
			path: path.clone(),
			schema_version: newer,
			expected_schema_version: CHAT_SCHEMA_VERSION,
			ready: false,
			commit_revision: None,
		}
	);
	assert_eq!(
		chat_store_badge_projection(path),
		Err(ChatStoreError::SchemaNotReady { found: newer, expected: CHAT_SCHEMA_VERSION })
	);
	let retryable: bool = conn
		.query_row(
			r#"SELECT retryable
			   FROM chat_legacy_room_blocks
			   WHERE product_id = ?1 AND room_id = ?2"#,
			params![ctx.product_id.as_str(), ROOM],
			|row| row.get(0),
		)
		.unwrap();
	assert!(retryable, "the pending import must survive the refused open");
}

#[test]
fn check_is_light_and_does_not_migrate() {
	let (dir, path, store) = open_store();
	let status = check_chat_store(path.to_string_lossy().into_owned()).unwrap();
	assert_eq!(status.schema_version, CHAT_SCHEMA_VERSION);
	assert_eq!(status.expected_schema_version, CHAT_SCHEMA_VERSION);
	assert!(status.ready);
	assert_eq!(status.commit_revision, Some(0));
	block_on(store.close()).unwrap();

	let empty = dir.path().join("empty.sqlite3");
	let conn = rusqlite::Connection::open(&empty).unwrap();
	conn.execute_batch("CREATE TABLE something (id INTEGER);").unwrap();
	drop(conn);
	let status = check_chat_store(empty.to_string_lossy().into_owned()).unwrap();
	assert_eq!(status.schema_version, 0);
	assert!(!status.ready);
	assert_eq!(status.commit_revision, None);
	let conn = rusqlite::Connection::open(&empty).unwrap();
	let version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
	assert_eq!(version, 0, "check must not migrate");
	let error = chat_store_badge_projection(empty.to_string_lossy().into_owned()).unwrap_err();
	assert_eq!(error, ChatStoreError::SchemaNotReady { found: 0, expected: CHAT_SCHEMA_VERSION });

	let missing = dir.path().join("missing.sqlite3");
	assert!(matches!(
		check_chat_store(missing.to_string_lossy().into_owned()),
		Err(ChatStoreError::Database { .. })
	));
}
