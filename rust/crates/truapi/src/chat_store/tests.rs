use std::path::PathBuf;

use futures::{channel::mpsc, executor::block_on};
use parity_scale_codec::Encode;
use rusqlite::params;
use truapi::latest::{
	ChatCustomBody, ChatCustomMessage, ChatFeedUpdate, ChatFile, ChatIconChange, ChatMessage,
	ChatMessageBody, ChatMessageContent, ChatMessageOrigin, ChatMessageStatus, ChatReply,
	ChatRoomBadge, ChatRoomConfig, ChatRoomFooter, ChatRoomMetadata, ChatRoomPreview,
	ChatRoomRegistrationStatus, GenericError, HostChatCreateRoomError, HostChatPostMessageError,
	HostChatSetRoomFooterRequest, HostChatUpdateFeedError, ImageSource,
};

use super::*;
use crate::{ProductId, host_logic::session::SessionInfo, platform::ChatPlatform};

const ROOM: &str = "lobby";

fn outbox_session(account: [u8; 32]) -> SessionInfo {
	SessionInfo { public_key: account, ..crate::test_support::session_info() }
}

fn signed_in() -> Arc<SessionState> {
	let session = SessionState::new();
	session.set_session(crate::test_support::session_info());
	session
}

#[test]
fn revisions_cover_import_unread_changes_and_deletion_without_replaying_a_burst() {
	use crate::test_support::next;

	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("example.dot");
	let mut revisions = store.observe_revisions();
	assert_eq!(next(&mut revisions).unwrap().unwrap(), 0);
	let rollback = block_on(store.write(|conn| {
		bump_revision(conn)?;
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

fn product_ctx(id: &str) -> ProductContext {
	ProductContext::new(ProductId::for_test(id))
}

fn open_store() -> (tempfile::TempDir, PathBuf, SqliteChatStore) {
	let dir = tempfile::tempdir().expect("temporary directory");
	let path = dir.path().join("chat.sqlite3");
	let store = block_on(SqliteChatStore::open(&path)).expect("chat store opens");
	(dir, path, store)
}

fn room_request(name: &str, config: ChatRoomConfig) -> HostChatCreateRoomRequest {
	HostChatCreateRoomRequest { room_id_source: ROOM.into(), name: name.into(), icon: None, config }
}

fn create_room(
	store: &SqliteChatStore,
	product: &ProductContext,
	room_id: &str,
	config: ChatRoomConfig,
) -> Result<ChatRoomRegistrationStatus, HostChatCreateRoomError> {
	block_on(ChatPlatform::create_chat_room(
		store,
		product,
		room_id.into(),
		room_request(room_id, config),
	))
}

fn room(
	store: &SqliteChatStore,
	product: &ProductContext,
	room_id: &str,
) -> Option<NativeChatRoom> {
	block_on(store.room(&product.product_id, room_id)).expect("room reads")
}

fn messages(
	store: &SqliteChatStore,
	product: &ProductContext,
	room_id: &str,
) -> Vec<NativeChatMessage> {
	block_on(store.messages(&product.product_id, room_id, None, None)).expect("messages read")
}

fn update(
	store: &SqliteChatStore,
	product: &ProductContext,
	room_id: &str,
	update: ChatFeedUpdate,
) -> Result<ChatFeedOutcome, GenericError> {
	block_on(
		store.update_feed_atomic(
			product,
			HostChatUpdateFeedRequest { room_id: room_id.into(), update },
		),
	)
}

fn message(id: &str, author: &str, text: &str) -> ChatMessage {
	ChatMessage {
		message_id: id.into(),
		origin: ChatMessageOrigin { participant_id: author.into() },
		timestamp: 1_700_000_000_000,
		body: ChatMessageBody::Text { text: text.into() },
		status: ChatMessageStatus::Sent,
		reply: None,
		edited_at: None,
		reactions: Vec::new(),
		request: false,
	}
}

fn new_message(id: &str, author: &str, text: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::New(message(id, author, text))
}

fn new_reply(id: &str, text: &str, reply_to: &str) -> ChatFeedUpdate {
	let mut message = message(id, "product", text);
	message.reply = Some(ChatReply { message_id: reply_to.into(), preview: None });
	ChatFeedUpdate::New(message)
}

fn edited(id: &str, text: &str, edited_at: u64) -> ChatFeedUpdate {
	ChatFeedUpdate::Edited {
		message_id: id.into(),
		body: ChatMessageBody::Text { text: text.into() },
		edited_at,
	}
}

fn replaced(id: &str, text: &str, reply_to: Option<&str>) -> ChatFeedUpdate {
	let mut message = message(id, "product", text);
	message.reply = reply_to.map(|id| ChatReply { message_id: id.into(), preview: None });
	ChatFeedUpdate::Replaced(message)
}

fn deleted(id: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::Deleted { message_id: id.into() }
}

fn placed(message_id: &str, participant_id: &str, emoji: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::ReactionPlaced {
		message_id: message_id.into(),
		participant_id: participant_id.into(),
		emoji: emoji.into(),
	}
}

fn removed(message_id: &str, participant_id: &str, emoji: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::ReactionRemoved {
		message_id: message_id.into(),
		participant_id: participant_id.into(),
		emoji: emoji.into(),
	}
}

fn room_preview(badge: Option<ChatRoomBadge>) -> ChatRoomPreview {
	ChatRoomPreview {
		timestamp: None,
		badge,
		last_message: None,
		last_reaction: None,
		unseen_reactions: 0,
		pinned: false,
		activity: None,
	}
}

fn stored_id(product: &ProductContext, room_id: &str, id: &str) -> String {
	let key = product_chat_key(&product.product_id, room_id);
	chat_stored_message_id(&key, id)
}

#[test]
fn the_room_lifecycle_keeps_declarations_and_revision() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("rooms.dot");
	let config = ChatRoomConfig { product_source: false, reaction_details: false };

	assert_eq!(
		create_room(&store, &ctx, ROOM, config.clone()),
		Ok(ChatRoomRegistrationStatus::New)
	);
	let created = room(&store, &ctx, ROOM).expect("the room exists");
	assert_eq!(created.name, ROOM);
	assert_eq!(created.config, config);
	assert_eq!(created.stored_config, None);
	assert_eq!(created.config_generation, 0);
	assert_eq!(created.footer, ChatRoomFooter::TextInput);
	assert_eq!(created.badge_kind, NativeChatBadgeKind::HostDefault);
	assert!(created.stored_preview.is_none());
	let after_new = block_on(store.commit_revision()).unwrap();
	assert_eq!(after_new, 1);

	// A repeated create with the same fields changes nothing and does not move
	// the commit revision.
	assert_eq!(
		create_room(&store, &ctx, ROOM, config.clone()),
		Ok(ChatRoomRegistrationStatus::Exists)
	);
	assert_eq!(block_on(store.commit_revision()).unwrap(), after_new);

	// Reaction details are unsupported for either message source.
	let reaction_config = ChatRoomConfig { product_source: false, reaction_details: true };
	assert_eq!(
		create_room(&store, &ctx, ROOM, reaction_config),
		Err(HostChatCreateRoomError::UnsupportedConfig)
	);
	let updated = room(&store, &ctx, ROOM).unwrap();
	assert_eq!(updated.config, config);
	assert_eq!(updated.stored_config, None);
	assert_eq!(updated.config_generation, 0);
	assert_eq!(block_on(store.commit_revision()).unwrap(), after_new);

	// A refused declaration must not switch the message source.
	let before = block_on(store.commit_revision()).unwrap();
	let unsupported = create_room(
		&store,
		&ctx,
		ROOM,
		ChatRoomConfig { product_source: true, reaction_details: true },
	);
	assert_eq!(unsupported, Err(HostChatCreateRoomError::UnsupportedConfig));
	assert_eq!(block_on(store.commit_revision()).unwrap(), before);
	assert_eq!(room(&store, &ctx, ROOM).unwrap().config_generation, 0);

	// Metadata changes keep or replace the icon and update every field.
	let name = "Renamed".to_string();
	let result = block_on(ChatPlatform::set_chat_room_metadata(
		&store,
		&ctx,
		HostChatSetRoomMetadataRequest {
			room_id: ROOM.into(),
			metadata: ChatRoomMetadata {
				name: name.clone(),
				description: Some("a room".into()),
				icon: ChatIconChange::Set(ImageSource::Archive("icon.png".into())),
				placeholder: Some("Say hello".into()),
			},
		},
	));
	assert_eq!(result, Ok(ChatRoomChangeOutcome::Applied));
	let metadata = room(&store, &ctx, ROOM).unwrap();
	assert_eq!(metadata.name, name);
	assert_eq!(metadata.description.as_deref(), Some("a room"));
	assert_eq!(metadata.placeholder.as_deref(), Some("Say hello"));
	assert_eq!(metadata.icon, Some(ImageSource::Archive("icon.png".into())));

	block_on(ChatPlatform::set_chat_room_metadata(
		&store,
		&ctx,
		HostChatSetRoomMetadataRequest {
			room_id: ROOM.into(),
			metadata: ChatRoomMetadata {
				name: name.clone(),
				description: None,
				icon: ChatIconChange::Remove,
				placeholder: None,
			},
		},
	))
	.unwrap();
	assert_eq!(room(&store, &ctx, ROOM).unwrap().icon, None);

	// Preview bytes stay verbatim and drive the badge projection columns.
	let preview_value = room_preview(Some(ChatRoomBadge::UnreadCount { count: 4 }));
	let preview_bytes = encode_chat_room_preview(preview_value.clone());
	block_on(ChatPlatform::set_chat_room_preview(
		&store,
		&ctx,
		HostChatSetRoomPreviewRequest { room_id: ROOM.into(), preview: preview_value },
	))
	.unwrap();
	let with_preview = room(&store, &ctx, ROOM).unwrap();
	assert_eq!(with_preview.stored_preview.as_deref(), Some(preview_bytes.as_slice()));
	assert_eq!(with_preview.badge_kind, NativeChatBadgeKind::UnreadCount);
	assert_eq!(with_preview.badge_count, 4);

	// Footer is stored as SCALE and defaults to the text input.
	block_on(ChatPlatform::set_chat_room_footer(
		&store,
		&ctx,
		HostChatSetRoomFooterRequest { room_id: ROOM.into(), footer: ChatRoomFooter::Empty },
	))
	.unwrap();
	assert_eq!(room(&store, &ctx, ROOM).unwrap().footer, ChatRoomFooter::Empty);
	block_on(ChatPlatform::set_chat_room_footer(
		&store,
		&ctx,
		HostChatSetRoomFooterRequest {
			room_id: ROOM.into(),
			footer: ChatRoomFooter::Card(ChatCustomMessage {
				message_type: "footer".into(),
				payload: vec![1, 2, 3],
			}),
		},
	))
	.unwrap();
	assert_eq!(
		room(&store, &ctx, ROOM).unwrap().footer,
		ChatRoomFooter::Card(ChatCustomMessage {
			message_type: "footer".into(),
			payload: vec![1, 2, 3],
		})
	);

	// Deleting removes the room and its history and leaves another product's
	// room with the same id alone.
	let other = product_ctx("other.dot");
	assert_eq!(
		create_room(&store, &other, ROOM, ChatRoomConfig::default()),
		Ok(ChatRoomRegistrationStatus::New)
	);
	assert_eq!(
		block_on(ChatPlatform::delete_chat_room(
			&store,
			&ctx,
			HostChatDeleteRoomRequest { room_id: ROOM.into() },
		)),
		Ok(ChatRoomChangeOutcome::Applied)
	);
	assert_eq!(room(&store, &ctx, ROOM), None);
	assert!(messages(&store, &ctx, ROOM).is_empty());
	assert_eq!(room(&store, &other, ROOM).unwrap().name, ROOM);
	assert_eq!(
		block_on(ChatPlatform::chat_room(&store, &ctx, ROOM.into())).unwrap(),
		ChatRoomState::Unknown
	);
}

#[test]
fn host_placed_room_is_upgraded_by_the_product_create_room() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("placed.dot");
	assert!(block_on(store.place_room(&ctx.product_id, ROOM, "Placed room")).unwrap());
	assert!(!block_on(store.place_room(&ctx.product_id, ROOM, "Ignored")).unwrap());
	let placed = room(&store, &ctx, ROOM).unwrap();
	assert_eq!(placed.name, "Placed room");
	assert_eq!(placed.icon, None);
	assert_eq!(placed.config, ChatRoomConfig::default());
	assert_eq!(placed.config_generation, 0);

	// The host refuses reaction details without changing the placed room.
	let unsupported = ChatRoomConfig { product_source: false, reaction_details: true };
	assert_eq!(
		create_room(&store, &ctx, ROOM, unsupported),
		Err(HostChatCreateRoomError::UnsupportedConfig)
	);
	assert_eq!(room(&store, &ctx, ROOM).unwrap().name, "Placed room");

	assert_eq!(
		create_room(&store, &ctx, ROOM, ChatRoomConfig::default()),
		Ok(ChatRoomRegistrationStatus::Exists)
	);
	let upgraded = room(&store, &ctx, ROOM).unwrap();
	assert_eq!(upgraded.name, ROOM);
	assert_eq!(upgraded.config, ChatRoomConfig::default());
	assert_eq!(upgraded.config_generation, 0);
}

#[test]
fn room_ids_follow_the_protocol_and_repeated_registration_is_idempotent() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("ids.dot");
	// A v1 product names its room; a v2 product uses the derived id the host
	// returns for its source. The two ids are distinct rooms, and each
	// registration is idempotent under its own id.
	assert_eq!(
		create_room(&store, &ctx, "jollity", ChatRoomConfig::default()),
		Ok(ChatRoomRegistrationStatus::New)
	);
	assert_eq!(
		create_room(&store, &ctx, "jollity", ChatRoomConfig::default()),
		Ok(ChatRoomRegistrationStatus::Exists)
	);
	let derived = ctx.product_id.chat_room_id("jollity");
	let derived_request = HostChatCreateRoomRequest {
		room_id_source: "jollity".into(),
		name: "Derived".into(),
		icon: None,
		config: ChatRoomConfig::default(),
	};
	assert_eq!(
		block_on(ChatPlatform::create_chat_room(
			&store,
			&ctx,
			derived.clone(),
			derived_request.clone(),
		)),
		Ok(ChatRoomRegistrationStatus::New)
	);
	assert_eq!(
		block_on(ChatPlatform::create_chat_room(&store, &ctx, derived.clone(), derived_request)),
		Ok(ChatRoomRegistrationStatus::Exists)
	);
	assert_eq!(block_on(store.list_rooms(&ctx.product_id)).unwrap().len(), 2);
	// The placed room keeps the literal id the host placed it under.
	assert!(block_on(store.place_room(&ctx.product_id, "placed", "Placed")).unwrap());
	assert!(room(&store, &ctx, "placed").is_some());
	assert_eq!(
		create_room(&store, &ctx, "placed", ChatRoomConfig::default()),
		Ok(ChatRoomRegistrationStatus::Exists)
	);
	assert_eq!(block_on(store.list_rooms(&ctx.product_id)).unwrap().len(), 3);
}

#[test]
fn room_subscribers_see_creation_and_deletion_when_the_caller_drops_at_commit() {
	use crate::test_support;

	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("example.dot");
	let mut rooms = store.subscribe_chat_rooms(&ctx);
	let empty = HostChatListSubscribeItem { rooms: vec![] };
	assert_eq!(test_support::next(&mut rooms), Some(Ok(empty.clone())));

	drop_at_commit(
		&store,
		store.create_chat_room(&ctx, ROOM.into(), room_request(ROOM, ChatRoomConfig::default())),
	);
	assert_eq!(
		test_support::next(&mut rooms),
		Some(Ok(HostChatListSubscribeItem {
			rooms: vec![ChatRoom {
				room_id: ROOM.into(),
				participating_as: ChatRoomParticipation::RoomHost,
			}],
		}))
	);

	drop_at_commit(&store, store.delete_room(&ctx.product_id, ROOM));
	assert_eq!(test_support::next(&mut rooms), Some(Ok(empty)));
}

fn drop_at_commit(store: &SqliteChatStore, write: impl Future) {
	use core::time::Duration;
	use std::sync;

	use futures::{StreamExt, future};

	const TIMEOUT: Duration = Duration::from_secs(5);
	let (arm, armed) = sync::mpsc::channel();
	let (committing, mut started) = mpsc::unbounded();
	let (release, proceed) = sync::mpsc::channel();
	block_on(store.write(move |conn| {
		conn.commit_hook(Some(move || {
			armed.try_recv().is_ok() &&
				(committing.unbounded_send(()).is_err() ||
					proceed.recv_timeout(TIMEOUT).is_err())
		}))?;
		Ok(())
	}))
	.unwrap();
	arm.send(()).unwrap();
	let pending = future::select(Box::pin(write), started.next());
	let future::Either::Right((Some(()), write)) = crate::test_support::finish(TIMEOUT, pending)
	else {
		panic!("the write must still be pending when SQLite reaches COMMIT");
	};
	drop(write);
	release.send(()).unwrap();
}

#[test]
fn room_list_starts_current_and_never_replays_an_older_snapshot() {
	use crate::test_support;

	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("example.dot");
	let mut rooms = store.subscribe_chat_rooms(&ctx);
	let next_ids = |item: HostChatListSubscribeItem| -> Vec<String> {
		item.rooms.into_iter().map(|room| room.room_id).collect()
	};
	for id in ["second", "first"] {
		create_room(&store, &ctx, id, ChatRoomConfig::default()).unwrap();
	}
	assert_eq!(next_ids(test_support::next(&mut rooms).unwrap().unwrap()), ["first", "second"]);
	create_room(&store, &product_ctx("other.dot"), "hidden", ChatRoomConfig::default()).unwrap();
	block_on(store.create_chat_room(
		&ctx,
		"first".into(),
		room_request("renamed", ChatRoomConfig::default()),
	))
	.unwrap();
	block_on(store.delete_room(&ctx.product_id, "second")).unwrap();
	assert_eq!(next_ids(test_support::next(&mut rooms).unwrap().unwrap()), ["first"]);
	block_on(store.close()).unwrap();
	assert!(
		matches!(test_support::next(&mut rooms), Some(Err(_))),
		"closing the database must surface a read failure, not an empty list"
	);
	assert_eq!(test_support::next(&mut rooms), None);
}

#[test]
fn a_placement_notifies_current_room_subscribers() {
	use futures::StreamExt;

	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("placed.dot");
	let mut rooms = ChatPlatform::subscribe_chat_rooms(&store, &ctx);
	let initial = block_on(rooms.next()).unwrap().unwrap();
	assert!(initial.rooms.is_empty());
	assert!(block_on(store.place_room(&ctx.product_id, "jollity", "Jollity")).unwrap());
	let updated = block_on(rooms.next()).unwrap().unwrap();
	assert_eq!(updated.rooms.len(), 1);
	assert_eq!(updated.rooms[0].room_id, "jollity");
	// A repeated placement changes nothing, so no new room list follows.
	assert!(!block_on(store.place_room(&ctx.product_id, "jollity", "Jollity")).unwrap());
	let mut cx = core::task::Context::from_waker(futures::task::noop_waker_ref());
	assert!(matches!(rooms.as_mut().poll_next(&mut cx), core::task::Poll::Pending));
}

#[test]
fn changing_product_source_discards_imported_history_and_preview() {
	let (dir, _path, store) = open_store();
	let ctx = product_ctx("discard.dot");
	assert_eq!(
		create_room(&store, &ctx, ROOM, ChatRoomConfig::default()),
		Ok(ChatRoomRegistrationStatus::New)
	);
	update(&store, &ctx, ROOM, new_message("m1", "product", "old")).unwrap();

	// Seed the stored configuration a native host could have kept from a
	// product-sourced room, with messages and a preview that must go.
	let product_source = ChatRoomConfig { product_source: true, reaction_details: false };
	let encoded = product_source.encode();
	let preview =
		encode_chat_room_preview(room_preview(Some(ChatRoomBadge::UnreadCount { count: 2 })));
	let dir_path = dir.path().to_path_buf();
	let room_key = product_chat_key(&ctx.product_id, ROOM);
	block_on(store.db.write(move |tx| {
		tx.execute(
			"UPDATE chat_rooms SET config = ?1, config_generation = 1, preview = ?2, badge_kind = 1, badge_count = 2 WHERE chat_key = ?3",
			params![encoded, preview, room_key],
		)?;
		Ok(())
	}))
	.unwrap();
	assert_eq!(messages(&store, &ctx, ROOM).len(), 1);
	let _ = dir_path;

	let config = ChatRoomConfig { product_source: false, reaction_details: false };
	assert_eq!(
		create_room(&store, &ctx, ROOM, config.clone()),
		Ok(ChatRoomRegistrationStatus::Exists)
	);
	let updated = room(&store, &ctx, ROOM).unwrap();
	assert_eq!(updated.config, config);
	assert_eq!(updated.config_generation, 2);
	assert!(messages(&store, &ctx, ROOM).is_empty());
	assert!(updated.stored_preview.is_none());
	assert_eq!(updated.badge_kind, NativeChatBadgeKind::HostDefault);
	assert_eq!(updated.badge_count, 0);
}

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
	)).map(|sent| sent.message)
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
		)).map(|sent| sent.message),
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
	)).map(|sent| sent.message)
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

	block_on(store.db.write(|tx| {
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
	block_on(store.db.write(|tx| {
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
	)).map(|sent| sent.message)
	.unwrap();
	assert_eq!(user.message_id, "u1");
	let retried = block_on(store.append_user_message(
		&ctx.product_id,
		ROOM,
		Some("u1".into()),
		reply_body,
		None,
		Some(10),
	)).map(|sent| sent.message);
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
	)).map(|sent| sent.message);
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
	)).map(|sent| sent.message)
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
	)).map(|sent| sent.message)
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

fn imported_message(
	id: &str,
	author: ChatMessageAuthor,
	origin: &str,
	order: i64,
	body: ChatMessageBody,
) -> ImportedChatMessage {
	ImportedChatMessage {
		message_id: id.into(),
		author,
		origin_participant_id: origin.into(),
		timestamp: 1_700_000_000_000 + order as u64,
		body,
		status: ChatMessageStatus::Sent,
		reply_to: None,
		edited_at: None,
		revision: None,
		order,
		unread: false,
		reactions: Vec::new(),
	}
}

fn imported_room(
	product: &ProductContext,
	room_id: &str,
	messages: Vec<ImportedChatMessage>,
) -> ImportedProductRoom {
	ImportedProductRoom {
		product_id: product.product_id.clone(),
		room_id: room_id.into(),
		name: "Imported room".into(),
		icon: None,
		footer: ChatRoomFooter::TextInput,
		created_at: 1_600_000_000_000,
		messages,
	}
}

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
	)).map(|sent| sent.message)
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
	)).map(|sent| sent.message);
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
				)).map(|sent| sent.message),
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
	)).map(|sent| sent.message)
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

mod outbox;
mod product_rooms;
mod user_actions;
