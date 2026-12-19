use super::*;
use futures::FutureExt;
use parity_scale_codec::Encode;
use std::{fs::read_to_string, path::Path};
use truapi::latest::ChatMessageContent;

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
// This host keeps only the default configuration, a room it takes part in as
// a bot reads as a bot room, and a room it never created reads as unknown. A
// read through the subscription would leave one subscriber for each read, so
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
	host.lock()
		.rooms
		.insert(RoomKey::new(&product().product_id, "lobby"), ChatRoomParticipation::Bot);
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

// This host keeps only the default configuration. It refuses another one in
// the call that would create the room, so no room is left with the behaviour
// that the product did not ask for.
#[test]
fn a_room_with_a_configuration_this_host_cannot_keep_is_not_created() {
	let host = CliChatHost::new(unlogged());
	let sourced = HostChatCreateRoomRequest {
		config: ChatRoomConfig { product_source: true, ..Default::default() },
		..room("support")
	};

	assert_eq!(
		futures::executor::block_on(host.create_chat_room(
			&product(),
			"support".to_string(),
			sourced
		)),
		Err(HostChatCreateRoomError::UnsupportedConfig)
	);
	assert!(
		host.lock().rooms.is_empty(),
		"a room left behind would have a behaviour that the product did not ask for"
	);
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
