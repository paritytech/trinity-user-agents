use super::*;
use futures::FutureExt;
use parity_scale_codec::Encode;
use std::{fs::read_to_string, path::Path};
use truapi::latest::{ChatMessage, ChatMessageContent, ChatMessageOrigin};

use crate::transcript::Transcript;

fn product() -> ProductContext {
	ProductContext::new(ProductId::for_test("chat.dot"))
}

/// A second product, which names its rooms as the first one does.
fn other_product() -> ProductContext {
	ProductContext::new(ProductId::for_test("other.dot"))
}

fn logged_to(path: &Path) -> ChatLog {
	ChatLog::new(Transcript::new(Some(path.to_path_buf()), "chat"))
}

fn unlogged() -> ChatLog {
	ChatLog::new(Transcript::new(None, "chat"))
}

fn create(
	host: &CliChatHost,
	product: &ProductContext,
	room_id: &str,
) -> ChatRoomRegistrationStatus {
	futures::executor::block_on(host.create_chat_room(product, room_id.to_string(), room(room_id)))
		.expect("a room with the default configuration is created")
}

fn post(
	host: &CliChatHost,
	product: &ProductContext,
	room_id: &str,
) -> Result<HostChatPostMessageResponse, HostChatPostMessageError> {
	futures::executor::block_on(host.post_chat_message(
		product,
		HostChatPostMessageRequest {
			room_id: room_id.to_string(),
			payload: text("hello"),
			alt: None,
		},
	))
}

/// The room ids of each list a room-list subscription delivered so far.
fn lists(
	rooms: &mut BoxStream<'static, Result<HostChatListSubscribeItem, GenericError>>,
) -> Vec<Vec<String>> {
	std::iter::from_fn(|| rooms.next().now_or_never().flatten())
		.map(|list| {
			let list = list.expect("a list, not an error");
			list.rooms.into_iter().map(|room| room.room_id).collect()
		})
		.collect()
}

fn text(text: &str) -> ChatMessageContent {
	ChatMessageContent::Text { text: text.to_string() }
}

fn room(room_id_source: &str) -> HostChatCreateRoomRequest {
	HostChatCreateRoomRequest {
		room_id_source: room_id_source.to_string(),
		name: "Support".to_string(),
		icon: None,
		config: Default::default(),
	}
}

#[test]
fn a_message_needs_a_room_this_host_created() {
	let transcript = tempfile::NamedTempFile::new().expect("a temp transcript");
	let host = CliChatHost::new(logged_to(transcript.path()));

	let posted = futures::executor::block_on(host.post_chat_message(
		&product(),
		HostChatPostMessageRequest {
			room_id: "support".to_string(),
			payload: text("hello"),
			alt: None,
		},
	));

	std::assert_matches!(posted, Err(HostChatPostMessageError::Unknown { .. }));
	// A refused message is not one this host was willing to store, so it
	// must not appear in the record a battery reads.
	assert_eq!(read_to_string(transcript.path()).expect("the transcript is readable"), "");
}

#[test]
fn a_stored_message_is_recorded_as_the_host_received_it() {
	let transcript = tempfile::NamedTempFile::new().expect("a temp transcript");
	let host = CliChatHost::new(logged_to(transcript.path()));
	futures::executor::block_on(host.create_chat_room(
		&product(),
		"support".to_string(),
		room("support"),
	))
	.expect("a new room is created");

	let payload = text("line one\nline two");
	let posted = futures::executor::block_on(host.post_chat_message(
		&product(),
		HostChatPostMessageRequest {
			room_id: "support".to_string(),
			payload: payload.clone(),
			alt: Some("Two lines".to_string()),
		},
	))
	.expect("a message posts into a room this host created");

	assert_eq!(posted.message_id, "m1");
	let transcript_text = read_to_string(transcript.path()).expect("the transcript is readable");
	let recorded: serde_json::Value = serde_json::from_str(
		transcript_text
			.lines()
			.next_back()
			.expect("the message is the last line, after the room"),
	)
	.expect("each line is one JSON object");
	assert_eq!(recorded["kind"], "message");
	// Two products can each have a room `support`, so the line names whose
	// room it is.
	assert_eq!(recorded["productId"], "chat.dot");
	assert_eq!(recorded["messageId"], "m1");
	assert_eq!(recorded["roomId"], "support");
	assert_eq!(recorded["variant"], "Text");
	// The payload as bytes, so a difference between what a product sent
	// and what the host received cannot hide behind a rendering.
	assert_eq!(recorded["payload"], hex::encode(payload.encode()));
	assert_eq!(recorded["alt"], "Two lines");
}

#[test]
fn a_room_appears_in_the_list_a_subscriber_already_holds() {
	let host = CliChatHost::new(unlogged());
	let mut rooms = host.subscribe_chat_rooms(&product());

	let snapshot = futures::executor::block_on(rooms.next())
		.expect("a subscription emits its snapshot")
		.expect("the snapshot is not an error");
	assert!(snapshot.rooms.is_empty());

	futures::executor::block_on(host.create_chat_room(
		&product(),
		"support".to_string(),
		room("support"),
	))
	.expect("a new room is created");

	let replacement = futures::executor::block_on(rooms.next())
		.expect("creating a room republishes the list")
		.expect("the replacement is not an error");
	assert_eq!(replacement.rooms.len(), 1);
	assert_eq!(replacement.rooms[0].room_id, "support");
}

// The core reads the room before each change to a room, and learns from it
// whether the product hosts the room and whether the host stores the messages.
// A room it takes part in as a bot reads as a bot room, and a room it never
// created reads as unknown. A subscription would leak one per read, so
// the room is read without one.
#[test]
fn a_room_read_answers_the_room_and_leaves_no_subscriber() {
	let host = CliChatHost::new(unlogged());
	futures::executor::block_on(host.create_chat_room(
		&product(),
		"support".to_string(),
		room("support"),
	))
	.expect("a new room is created");
	let mut lobby = Room::new(&room("lobby"));
	lobby.participating_as = ChatRoomParticipation::Bot;
	host.lock().rooms.insert(RoomKey::new(&product().product_id, "lobby"), lobby);
	let read = |room_id: &str| {
		futures::executor::block_on(host.chat_room(&product(), room_id.to_string()))
			.expect("the host reads its rooms")
	};

	for _ in 0..3 {
		assert_eq!(read("support"), ChatRoomState::Hosted { config: ChatRoomConfig::default() });
	}
	assert_eq!(read("lobby"), ChatRoomState::Bot);
	assert_eq!(read("missing"), ChatRoomState::Unknown);
	assert!(
		host.lock().subscribers.is_empty(),
		"a read that subscribes would leave one subscriber behind for each room change"
	);
}

fn message(id: &str, participant: &str) -> ChatMessage {
	ChatMessage {
		message_id: id.into(),
		origin: ChatMessageOrigin { participant_id: participant.into() },
		timestamp: 1,
		body: ChatMessageBody::Text { text: "original".into() },
		status: ChatMessageStatus::Sent,
		reply: None,
		edited_at: None,
		reactions: Vec::new(),
		request: false,
	}
}

fn feed(update: ChatFeedUpdate) -> HostChatUpdateFeedRequest {
	HostChatUpdateFeedRequest { room_id: "support".into(), update }
}

fn preview() -> HostChatSetRoomPreviewRequest {
	HostChatSetRoomPreviewRequest {
		room_id: "support".into(),
		preview: ChatRoomPreview {
			timestamp: Some(8),
			badge: None,
			last_message: None,
			last_reaction: None,
			unseen_reactions: 0,
			pinned: true,
			activity: None,
		},
	}
}

fn metadata() -> HostChatSetRoomMetadataRequest {
	HostChatSetRoomMetadataRequest {
		room_id: "support".into(),
		metadata: ChatRoomMetadata {
			name: "Questions".into(),
			description: Some("Replies".into()),
			icon: ChatIconChange::Keep,
			placeholder: Some("Ask a question".into()),
		},
	}
}

#[tokio::test]
async fn both_headless_worker_roles_keep_declarations_and_discard_history_on_source_change() {
	use crate::{Cli, Command};
	use clap::Parser;

	for role in ["signing-host", "pairing-host"] {
		let kind = |execution| {
			let args = ["truapi-host", role, "--execution-kind", execution];
			match Cli::try_parse_from(args).unwrap().command {
				Command::SigningHost(args) => args.execution_kind,
				Command::PairingHost(args) => args.execution_kind,
				_ => unreachable!("only the two headless roles are under test"),
			}
		};
		assert!(kind("app").chat_host().is_none(), "an App cannot gain Chat access");
		let mut host = kind("worker").chat_host().expect("a Worker has Chat");
		Arc::get_mut(&mut host).unwrap().log = unlogged();
		let product = product();
		let key = RoomKey::new(&product.product_id, "support");
		create(&host, &product, "support");
		assert_eq!(
			host.set_chat_room_metadata(&product, metadata()).await,
			Ok(ChatRoomChangeOutcome::Applied)
		);
		assert_eq!(
			host.set_chat_room_preview(&product, preview()).await,
			Ok(ChatRoomChangeOutcome::Applied)
		);
		let pushed = feed(ChatFeedUpdate::New(message("one", "peer")));
		assert_eq!(
			host.update_chat_feed(&product, pushed.clone(), true).await,
			Ok(ChatFeedOutcome::Applied)
		);
		for product_source in [false, true] {
			let config = ChatRoomConfig { product_source, reaction_details: true };
			let request = HostChatCreateRoomRequest { config: config.clone(), ..room("support") };
			assert_eq!(
				host.create_chat_room(&product, "support".into(), request).await,
				Ok(ChatRoomRegistrationStatus::Exists)
			);
			assert_eq!(
				host.chat_room(&product, "support".into()).await,
				Ok(ChatRoomState::Hosted { config })
			);
			let state = host.lock();
			let stored = &state.rooms[&key];
			assert_eq!(stored.metadata.name, "Questions");
			assert_eq!(stored.metadata.icon, ChatIconChange::Remove);
			assert_eq!(stored.messages.is_empty(), product_source);
			assert_eq!(stored.preview.is_none(), product_source);
		}
		assert!(post(&host, &product, "support").is_err(), "a product source takes no posts");
		for _ in 0..2 {
			assert_eq!(
				host.update_chat_feed(&product, pushed.clone(), false).await,
				Ok(ChatFeedOutcome::Applied)
			);
		}
		assert!(host.lock().rooms[&key].messages.is_empty(), "no product history is stored");
		let delete = HostChatDeleteRoomRequest { room_id: "support".into() };
		assert_eq!(
			host.delete_chat_room(&product, delete).await,
			Ok(ChatRoomChangeOutcome::Applied)
		);
		assert_eq!(host.chat_room(&product, "support".into()).await, Ok(ChatRoomState::Unknown));
	}
}

#[tokio::test]
async fn feed_writes_are_typed_and_only_applied_changes_reach_the_transcript() {
	use ChatFeedUpdate::*;

	let transcript = tempfile::NamedTempFile::new().unwrap();
	let host = CliChatHost::new(logged_to(transcript.path()));
	let product = product();
	let other = other_product();
	let key = RoomKey::new(&product.product_id, "support");
	let id = "one".to_owned();
	create(&host, &product, "support");
	let new = New(message(&id, "peer"));
	let delete = Deleted { message_id: id.clone() };
	assert_eq!(
		host.update_chat_feed(&other, feed(new.clone()), true).await,
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownRoom })
	);
	let push = |update| host.update_chat_feed(&product, feed(update), true);
	assert_eq!(push(new.clone()).await, Ok(ChatFeedOutcome::Applied));
	for (update, error) in [
		(new, HostChatUpdateFeedError::DuplicateMessage),
		(New(message("spoof", "user")), HostChatUpdateFeedError::NotOwner),
		(
			ReactionPlaced {
				message_id: id.clone(),
				participant_id: "user".into(),
				emoji: "👍".into(),
			},
			HostChatUpdateFeedError::NotOwner,
		),
		(Deleted { message_id: "missing".into() }, HostChatUpdateFeedError::UnknownMessage),
	] {
		assert_eq!(push(update).await, Ok(ChatFeedOutcome::Refused { error }));
	}
	let edit = Edited {
		message_id: id.clone(),
		body: ChatMessageBody::Text { text: "edited".into() },
		edited_at: 2,
	};
	let react = ReactionPlaced {
		message_id: id.clone(),
		participant_id: "peer".into(),
		emoji: "👍".into(),
	};
	for update in [edit, react.clone(), react] {
		assert_eq!(push(update).await, Ok(ChatFeedOutcome::Applied));
	}
	let stored_id = chat_rooms::chat_stored_message_id("support", &id);
	{
		let state = host.lock();
		let saved = &state.rooms[&key].messages[&stored_id];
		assert_eq!(saved.body, Some(ChatMessageBody::Text { text: "edited".into() }));
		assert_eq!(saved.reactions.len(), 1, "a repeated reaction counts once");
	}
	for update in [
		Replaced(message(&id, "someone else")),
		ReactionRemoved {
			message_id: id.clone(),
			participant_id: "peer".into(),
			emoji: "👍".into(),
		},
		StatusChanged { message_id: id, status: ChatMessageStatus::Read },
	] {
		assert_eq!(push(update).await, Ok(ChatFeedOutcome::Applied));
	}
	{
		let state = host.lock();
		let saved = &state.rooms[&key].messages[&stored_id];
		assert_eq!(
			(saved.body.clone(), saved.edited_at, saved.status),
			(Some(message("one", "peer").body), Some(2), ChatMessageStatus::Sent),
			"replacement keeps the edit mark; a receipt cannot change a product message"
		);
		assert!(saved.reactions.is_empty(), "removal cancels the placement");
	}
	assert_eq!(push(delete.clone()).await, Ok(ChatFeedOutcome::Applied));
	assert_eq!(
		push(delete).await,
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownMessage })
	);
	let lines: Vec<serde_json::Value> = read_to_string(transcript.path())
		.unwrap()
		.lines()
		.map(|line| serde_json::from_str(line).unwrap())
		.collect();
	assert_eq!(lines.len(), 9, "one room declaration and eight accepted updates");
	assert!(lines.iter().all(|line| line["productId"] == "chat.dot"), "no cross-product line");
}

#[tokio::test]
async fn posted_and_pushed_messages_share_the_room_id_space() {
	let host = CliChatHost::new(unlogged());
	let product = product();
	create(&host, &product, "support");
	let push = |update| host.update_chat_feed(&product, feed(update), true);
	let new = |id: &str| ChatFeedUpdate::New(message(id, "peer"));
	assert_eq!(push(new("m1")).await, Ok(ChatFeedOutcome::Applied));
	let posted = post(&host, &product, "support").unwrap();
	assert_eq!(posted.message_id, "m2", "m1 belongs to the pushed message");
	assert_eq!(
		push(new(&posted.message_id)).await,
		Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::DuplicateMessage })
	);
	let edit = ChatFeedUpdate::Edited {
		message_id: posted.message_id.clone(),
		body: ChatMessageBody::Text { text: "revision".into() },
		edited_at: 3,
	};
	assert_eq!(push(edit).await, Ok(ChatFeedOutcome::Applied));
	let delete = ChatFeedUpdate::Deleted { message_id: posted.message_id };
	assert_eq!(push(delete).await, Ok(ChatFeedOutcome::Applied));
	assert_eq!(push(new("m2")).await, Ok(ChatFeedOutcome::Applied));
}

#[tokio::test]
async fn only_the_owning_product_observes_room_changes_and_deletion() {
	let host = CliChatHost::new(unlogged());
	let (first, second) = (product(), other_product());
	create(&host, &first, "support");
	assert!(
		host.set_chat_room_metadata(&second, metadata()).await.is_err(),
		"no foreign metadata write"
	);
	assert!(
		host.set_chat_room_preview(&second, preview()).await.is_err(),
		"no foreign preview write"
	);
	create(&host, &second, "support");
	let mut own = host.subscribe_chat_rooms(&first);
	let mut theirs = host.subscribe_chat_rooms(&second);
	let push = feed(ChatFeedUpdate::New(message("same", "peer")));
	for product in [&first, &second] {
		assert_eq!(
			host.update_chat_feed(product, push.clone(), true).await,
			Ok(ChatFeedOutcome::Applied)
		);
	}
	host.set_chat_room_metadata(&first, metadata()).await.unwrap();
	host.set_chat_room_preview(&first, preview()).await.unwrap();
	for _ in 0..2 {
		let delete = HostChatDeleteRoomRequest { room_id: "support".into() };
		assert_eq!(host.delete_chat_room(&first, delete).await, Ok(ChatRoomChangeOutcome::Applied));
	}
	assert_eq!(lists(&mut own), [vec!["support"], vec![]]);
	assert_eq!(lists(&mut theirs), [vec!["support"]]);
	let state = host.lock();
	let remaining = &state.rooms[&RoomKey::new(&second.product_id, "support")];
	assert_eq!(remaining.metadata.name, "Support");
	assert_eq!(remaining.preview, None);
	assert_eq!(remaining.messages.len(), 1);
}

/// A first-version product names its rooms itself, so two products can each
/// have a room `main`. Each creates and lists its own, and a subscriber is
/// told only of the rooms of its product.
#[test]
fn two_products_keep_their_rooms_of_one_id_apart() {
	let host = CliChatHost::new(unlogged());
	let (first, second) = (product(), other_product());
	let mut first_lists = host.subscribe_chat_rooms(&first);
	let mut second_lists = host.subscribe_chat_rooms(&second);

	assert_eq!(
		[create(&host, &first, "main"), create(&host, &second, "main")],
		[ChatRoomRegistrationStatus::New, ChatRoomRegistrationStatus::New],
		"the second product creates a room of its own, not the room of the first"
	);
	create(&host, &second, "lobby");

	assert_eq!(lists(&mut first_lists), [vec![], vec!["main"]]);
	assert_eq!(lists(&mut second_lists), [vec![], vec!["main"], vec!["lobby", "main"]]);
}

/// The core reads the room before each change, and a host that answered with
/// the room of another product would let one product post into it.
#[test]
fn a_room_of_another_product_is_an_unknown_room() {
	let transcript = tempfile::NamedTempFile::new().expect("a temp transcript");
	let host = CliChatHost::new(logged_to(transcript.path()));
	create(&host, &product(), "support");
	let recorded = || read_to_string(transcript.path()).expect("the transcript is readable");
	let before = recorded();
	let other = other_product();

	assert_eq!(
		futures::executor::block_on(host.chat_room(&other, "support".to_string())),
		Ok(ChatRoomState::Unknown)
	);
	std::assert_matches!(
		post(&host, &other, "support"),
		Err(HostChatPostMessageError::Unknown { .. })
	);
	assert_eq!(recorded(), before, "a message the host refused is not in the transcript");
	assert_eq!(
		post(&host, &product(), "support").map(|posted| posted.message_id),
		Ok("m1".to_string())
	);
}

/// A bot id, like a room id, is unique only among the bots of one product.
#[test]
fn each_product_registers_its_own_bots() {
	let host = CliChatHost::new(unlogged());
	let register = |product: &ProductContext| {
		let request = HostChatRegisterBotRequest {
			bot_id: "helper".to_string(),
			name: "Helper".to_string(),
			icon: String::new(),
		};
		futures::executor::block_on(host.register_chat_bot(product, request))
			.expect("a bot registers")
			.status
	};

	assert_eq!(
		[register(&product()), register(&other_product()), register(&product())],
		[
			ChatBotRegistrationStatus::New,
			ChatBotRegistrationStatus::New,
			ChatBotRegistrationStatus::Exists
		],
		"the bot of another product must not tell a product that its bot exists"
	);
}

/// A run that selects another product leaves the room lists of the earlier
/// product closed. No room of that product changes again, so a change of any
/// product drops them, or each change of product would leave more behind.
#[test]
fn a_change_drops_the_closed_subscribers_of_every_product() {
	let host = CliChatHost::new(unlogged());
	drop(host.subscribe_chat_rooms(&product()));

	create(&host, &other_product(), "main");

	assert!(host.lock().subscribers.is_empty());
}
