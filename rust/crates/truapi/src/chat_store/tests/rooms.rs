//! Room lifecycle and changes visible to subscribers.

use futures::executor;
use truapi::latest::{ChatRoom, ChatRoomParticipation, HostChatListSubscribeItem};

use super::{
	ChatCustomMessage, ChatIconChange, ChatPlatform, ChatRoomBadge, ChatRoomChangeOutcome,
	ChatRoomConfig, ChatRoomFooter, ChatRoomMetadata, ChatRoomRegistrationStatus, ChatRoomState,
	Encode, HostChatCreateRoomError, HostChatCreateRoomRequest, HostChatDeleteRoomRequest,
	HostChatSetRoomFooterRequest, HostChatSetRoomMetadataRequest, HostChatSetRoomPreviewRequest,
	ImageSource, NativeChatBadgeKind, ROOM, SqliteChatStore, block_on, create_room,
	encode_chat_room_preview, messages, mpsc, new_message, open_store, params, product_chat_key,
	product_ctx, room, room_preview, room_request, update,
};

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

	use futures::{
		StreamExt,
		future::{self, Either},
	};

	const TIMEOUT: Duration = Duration::from_secs(5);
	let (arm, armed) = sync::mpsc::channel();
	let (committing, mut started) = mpsc::unbounded();
	let (release, proceed) = sync::mpsc::channel();
	executor::block_on(store.write(move |conn| {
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
	let Either::Right((Some(()), write)) = crate::test_support::finish(TIMEOUT, pending) else {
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
	executor::block_on(store.create_chat_room(
		&ctx,
		"first".into(),
		room_request("renamed", ChatRoomConfig::default()),
	))
	.unwrap();
	executor::block_on(store.delete_room(&ctx.product_id, "second")).unwrap();
	assert_eq!(next_ids(test_support::next(&mut rooms).unwrap().unwrap()), ["first"]);
	executor::block_on(store.close()).unwrap();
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
	block_on(store.shared.db.write(move |tx| {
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
