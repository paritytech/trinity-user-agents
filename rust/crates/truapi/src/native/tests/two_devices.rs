//! Two hosts, each with its own chat store and a Worker of the same product,
//! and a relay between the two Workers; and two hosts one after the other on
//! one store.
//!
//! The Workers here are test code that speaks the wire: each takes the user
//! actions of its host, acknowledges them, and hands them to the other Worker,
//! which writes them into its own host with `update_feed` and reports delivery
//! and reading back. The hosts, their chat stores and the frames between host
//! and Worker are the real ones.

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use parity_scale_codec::{Decode, Encode};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use truapi::{
	latest::{
		ChatFeedUpdate, ChatMessage, ChatMessageBody, ChatMessageOrigin, ChatMessageStatus,
		ChatReply, ChatUserAction, ProductChatUserActionRequest,
	},
	versioned::chat as versioned,
};

use super::*;
use crate::{
	chat_store::{NativeChatMessage, NativeChatSendRoute, NativeChatStore},
	frame::{
		MESSAGE_TYPE_RECEIVE, MESSAGE_TYPE_REQUEST, MESSAGE_TYPE_START, Payload, ProtocolMessage,
		request_ids,
	},
	generated::wire_table::CHAT_USER_ACTION,
};

type Socket =
	tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const PRODUCT: &str = "chat-product.dot";
const WAIT: Duration = Duration::from_secs(10);

/// One device: its host runtime and chat store, and the Worker of the
/// product, dialled in over the host's bridge.
struct Device {
	dir: tempfile::TempDir,
	store: Arc<NativeChatStore>,
	host: Arc<NativeTrUApiHostRuntime>,
	_claim: Arc<crate::WorkerHold>,
	execution: Arc<NativeProductExecution>,
	worker: Socket,
	room_id: String,
	next_request: u32,
}

impl Device {
	async fn open() -> Self {
		let dir = tempfile::tempdir().expect("temporary directory");
		let store = crate::chat_store::open_chat_store(
			dir.path().join("chat.sqlite3").to_string_lossy().into_owned(),
		)
		.expect("chat store opens");
		Self::on_store(dir, store).await
	}

	/// A new host runtime on `store`, which the app keeps open meanwhile.
	async fn on_store(dir: tempfile::TempDir, store: Arc<NativeChatStore>) -> Self {
		let (host, claim, attempt) = claimed_attempt(native_host_runtime_config(), PRODUCT);
		assert!(host.set_chat_store(store.clone()), "a fresh runtime takes the chat store");
		let callbacks = Arc::new(EventCallbacks::new());
		let execution = attempt
			.open_execution(ExecutionCallbacks {
				host: callbacks.clone(),
				chat: Some(callbacks),
				game: None,
			})
			.expect("Chat execution should open");
		execution.set_chat_enabled(true);
		let endpoint = execution.start_ws_bridge(0).expect("start bridge");
		let url = format!("ws://127.0.0.1:{}/?t={}", endpoint.port, endpoint.token);
		let (worker, _) = tokio_tungstenite::connect_async(&url).await.expect("dial");
		let mut device = Self {
			dir,
			store,
			host,
			_claim: claim,
			execution,
			worker,
			room_id: String::new(),
			next_request: 0,
		};
		device.declare_room().await;
		device
	}

	/// Stop this host runtime and its Worker, and keep the store, as an app
	/// does when it drops the runtime and builds another.
	fn stop(self) -> (tempfile::TempDir, Arc<NativeChatStore>) {
		self.execution.stop_ws_bridge();
		(self.dir, self.store)
	}

	async fn create_room(
		&mut self,
	) -> Result<
		versioned::HostChatCreateRoomResponse,
		truapi::CallError<versioned::HostChatCreateRoomError>,
	> {
		let create =
			versioned::HostChatCreateRoomRequest::V2(truapi::latest::HostChatCreateRoomRequest {
				room_id_source: "conversation".into(),
				name: "Conversation".into(),
				icon: None,
				config: truapi::latest::ChatRoomConfig::default(),
			});
		self.call("chat_create_room", create.encode()).await
	}

	/// What the Worker does when it starts: declare the room, then register
	/// it for user actions.
	async fn declare_room(&mut self) {
		let created = self.create_room().await;
		let Ok(versioned::HostChatCreateRoomResponse::V2(created)) = created else {
			panic!("the room is created: {created:?}");
		};
		self.room_id = created.room_id;
		let register = versioned::HostChatRegisterUserActionsRequest::V3(
			truapi::latest::HostChatRegisterUserActionsRequest { room_id: self.room_id.clone() },
		);
		let registered: Result<
			versioned::HostChatRegisterUserActionsResponse,
			truapi::CallError<versioned::HostChatRegisterUserActionsError>,
		> = self.call("chat_register_user_actions", register.encode()).await;
		assert!(registered.is_ok(), "the host serves user actions: {registered:?}");
	}

	async fn call<T: Decode>(&mut self, method: &str, value: Vec<u8>) -> T {
		self.next_request += 1;
		let request_id = format!("p:{}", self.next_request);
		let ids = request_ids(method).expect("known chat request method");
		let frame = ProtocolMessage {
			request_id: request_id.clone(),
			payload: Payload {
				trait_id: ids.trait_id,
				method_id: ids.method_id,
				message_type: MESSAGE_TYPE_REQUEST,
				value,
			},
		};
		self.worker.send(WsMessage::Binary(frame.encode())).await.expect("send request");
		let answer = self.next_frame(|frame| frame.request_id == request_id).await;
		T::decode(&mut &answer.payload.value[..]).expect("decode the answer")
	}

	async fn next_frame(&mut self, wanted: impl Fn(&ProtocolMessage) -> bool) -> ProtocolMessage {
		tokio::time::timeout(WAIT, async {
			loop {
				match self.worker.next().await {
					Some(Ok(WsMessage::Binary(bytes))) => {
						let frame =
							ProtocolMessage::decode(&mut &bytes[..]).expect("decode frame");
						if wanted(&frame) {
							return frame;
						}
					},
					Some(Ok(_)) => continue,
					Some(Err(error)) => panic!("ws error: {error}"),
					None => panic!("connection closed"),
				}
			}
		})
		.await
		.expect("the frame arrives")
	}

	/// The next user action the host sends the Worker, which the Worker
	/// acknowledges: it took the action and queued it for the other device.
	async fn take_user_action(&mut self) -> ProductChatUserActionRequest {
		let (request, answer) = self.receive_user_action().await;
		self.worker.send(answer).await.expect("acknowledge");
		request
	}

	async fn receive_user_action(&mut self) -> (ProductChatUserActionRequest, WsMessage) {
		let start = self
			.next_frame(|frame| {
				(frame.payload.trait_id, frame.payload.method_id) ==
					(CHAT_USER_ACTION.trait_id, CHAT_USER_ACTION.method_id) &&
					frame.payload.message_type == MESSAGE_TYPE_START
			})
			.await;
		let versioned::ProductChatUserActionRequest::V2(request) =
			Decode::decode(&mut &start.payload.value[..]).expect("a v0.2 user action decodes");
		let answer = ProtocolMessage {
			request_id: start.request_id,
			payload: Payload {
				message_type: MESSAGE_TYPE_RECEIVE,
				value: versioned::ProductChatUserActionResponse::V2(
					truapi::latest::ProductChatUserActionResponse::Acknowledged,
				)
				.encode(),
				..start.payload
			},
		};
		(request, WsMessage::Binary(answer.encode()))
	}

	/// The Worker writes what the other device reported into its host.
	async fn update_feed(
		&mut self,
		update: ChatFeedUpdate,
	) -> Result<(), truapi::CallError<truapi::latest::HostChatUpdateFeedError>> {
		let request =
			versioned::HostChatUpdateFeedRequest::V2(truapi::latest::HostChatUpdateFeedRequest {
				room_id: self.room_id.clone(),
				update,
			});
		let answer: Result<
			versioned::HostChatUpdateFeedResponse,
			truapi::CallError<versioned::HostChatUpdateFeedError>,
		> = self.call("chat_update_feed", request.encode()).await;
		answer.map(drop).map_err(crate::interrupt::interrupt_into_latest)
	}

	/// The user writes a message, as the native chat screen stores it.
	fn write(&self, id: &str, text: &str, quoting: Option<&str>) -> NativeChatSendRoute {
		let quoted = quoting.map(|id| self.message(id).stored_id);
		futures::executor::block_on(self.store.append_user_message(
			ProductId::for_test(PRODUCT),
			self.room_id.clone(),
			Some(id.into()),
			ChatMessageBody::Text { text: text.into() },
			quoted,
			Some(1_700_000_000_000),
		))
		.expect("the user message is stored")
		.route
	}

	fn messages(&self) -> Vec<NativeChatMessage> {
		futures::executor::block_on(self.store.messages(
			ProductId::for_test(PRODUCT),
			self.room_id.clone(),
			None,
			None,
		))
		.expect("messages read")
	}

	fn message(&self, id: &str) -> NativeChatMessage {
		self.messages()
			.into_iter()
			.find(|message| message.message_id == id)
			.unwrap_or_else(|| panic!("the device holds {id}"))
	}

	async fn status_becomes(&self, id: &str, status: ChatMessageStatus) {
		tokio::time::timeout(WAIT, async {
			while self.message(id).status != status {
				tokio::time::sleep(Duration::from_millis(10)).await;
			}
		})
		.await
		.unwrap_or_else(|_| panic!("{id} becomes {status:?}, is {:?}", self.message(id).status));
	}
}

/// What the other device's Worker writes into its host for one user action.
/// A seen mark arrives there as the read receipt of the message.
fn relayed(action: ChatUserAction) -> ChatFeedUpdate {
	match action {
		ChatUserAction::NewMessage { body, reply_to, message_id, timestamp } => {
			ChatFeedUpdate::New(ChatMessage {
				message_id: message_id.expect("the host names each message it sends"),
				origin: ChatMessageOrigin { participant_id: "contact".into() },
				timestamp: timestamp.expect("the host gives each message its time"),
				body,
				status: ChatMessageStatus::Delivered,
				// The quote names the message by the id both devices know it
				// by. A preview would show the receiving user as an author,
				// which a product cannot write into a room the host stores.
				reply: reply_to.map(|message_id| ChatReply { message_id, preview: None }),
				edited_at: None,
				reactions: Vec::new(),
				request: false,
			})
		},
		ChatUserAction::EditMessage { message_id, body } => {
			ChatFeedUpdate::Edited { message_id, body, edited_at: 1_700_000_000_500 }
		},
		ChatUserAction::ReactionPlaced { message_id, emoji } => ChatFeedUpdate::ReactionPlaced {
			message_id,
			participant_id: "contact".into(),
			emoji,
		},
		ChatUserAction::ReactionRemoved { message_id, emoji } => ChatFeedUpdate::ReactionRemoved {
			message_id,
			participant_id: "contact".into(),
			emoji,
		},
		ChatUserAction::Seen { message_id } => {
			ChatFeedUpdate::StatusChanged { message_id, status: ChatMessageStatus::Read }
		},
		other => panic!("the user did not do {other:?}"),
	}
}

/// Carry one user action from `from` to `to`: `from`'s Worker takes it, `to`'s
/// Worker applies it, and a delivery or read receipt travels back.
async fn relay(from: &mut Device, to: &mut Device) -> ProductChatUserActionRequest {
	let request = from.take_user_action().await;
	let update = relayed(request.action.clone());
	let delivered = match &update {
		ChatFeedUpdate::New(message) => Some(message.message_id.clone()),
		_ => None,
	};
	to.update_feed(update).await.expect("the other device stores the change");
	if let Some(message_id) = delivered {
		let receipt =
			ChatFeedUpdate::StatusChanged { message_id, status: ChatMessageStatus::Delivered };
		from.update_feed(receipt).await.expect("the delivery receipt lands");
	}
	request
}

#[test]
fn two_devices_keep_quotes_edits_reactions_and_receipts_of_one_conversation() {
	let rt = tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.expect("test runtime");
	rt.block_on(async {
		let mut alice = Device::open().await;
		let mut bob = Device::open().await;

		// A message keeps the id it was given on the sending device, and its
		// status follows only real evidence.
		assert_eq!(alice.write("a1", "hello", None), NativeChatSendRoute::UserAction);
		assert_eq!(alice.message("a1").status, ChatMessageStatus::Preparing);
		let sent = relay(&mut alice, &mut bob).await;
		alice.status_becomes("a1", ChatMessageStatus::Delivered).await;
		assert_eq!(bob.message("a1").origin.participant_id, "contact");
		assert!(bob.message("a1").unread, "delivered is not read");

		// A second copy of the same message reaches the other device once.
		assert_eq!(
			bob.update_feed(relayed(sent.action)).await,
			Err(truapi::CallError::Domain(
				truapi::latest::HostChatUpdateFeedError::DuplicateMessage
			))
		);

		// Reading on the other device turns the original message Read.
		futures::executor::block_on(bob.store.mark_messages_seen(
			ProductId::for_test(PRODUCT),
			bob.room_id.clone(),
			vec!["a1".into()],
			vec![],
		))
		.expect("bob sees a1");
		let seen = relay(&mut bob, &mut alice).await;
		assert_eq!(seen.action, ChatUserAction::Seen { message_id: "a1".into() });
		alice.status_becomes("a1", ChatMessageStatus::Read).await;

		// A quote keeps its reference on both devices.
		assert_eq!(bob.write("b1", "hi alice", Some("a1")), NativeChatSendRoute::UserAction);
		relay(&mut bob, &mut alice).await;
		let quote = alice.message("b1");
		assert_eq!(
			(quote.reply_to.as_deref(), quote.reply_to_message_id.as_deref()),
			(Some("a1"), Some("a1")),
			"alice's copy quotes her own message"
		);
		bob.status_becomes("b1", ChatMessageStatus::Delivered).await;

		// An edit reaches the other device's copy.
		futures::executor::block_on(bob.store.edit_user_message(
			ProductId::for_test(PRODUCT),
			bob.room_id.clone(),
			"b1".into(),
			"hi alice, edited".into(),
			Some(1_700_000_000_400),
		))
		.expect("bob edits b1");
		relay(&mut bob, &mut alice).await;
		assert_eq!(
			alice.message("b1").body,
			ChatMessageBody::Text { text: "hi alice, edited".into() }
		);

		// A reaction is placed and removed on the other device's message.
		let reactions_of_contact = |device: &Device, id: &str| -> Vec<(String, u32, bool)> {
			device
				.message(id)
				.reactions
				.into_iter()
				.map(|summary| (summary.emoji, summary.count, summary.reacted_by_user))
				.collect()
		};
		futures::executor::block_on(alice.store.place_user_reaction(
			ProductId::for_test(PRODUCT),
			alice.room_id.clone(),
			"b1".into(),
			"👍".into(),
		))
		.expect("alice reacts");
		relay(&mut alice, &mut bob).await;
		assert_eq!(reactions_of_contact(&bob, "b1"), [("👍".to_string(), 1, false)]);
		futures::executor::block_on(alice.store.remove_user_reaction(
			ProductId::for_test(PRODUCT),
			alice.room_id.clone(),
			"b1".into(),
			"👍".into(),
		))
		.expect("alice takes the reaction back");
		relay(&mut alice, &mut bob).await;
		assert_eq!(reactions_of_contact(&bob, "b1"), []);

		// A Worker that declares the room again without registering takes the
		// device back to MessagePosted, and no user action goes out.
		let create =
			versioned::HostChatCreateRoomRequest::V2(truapi::latest::HostChatCreateRoomRequest {
				room_id_source: "conversation".into(),
				name: "Conversation".into(),
				icon: None,
				config: truapi::latest::ChatRoomConfig::default(),
			});
		let _: Result<
			versioned::HostChatCreateRoomResponse,
			truapi::CallError<versioned::HostChatCreateRoomError>,
		> = alice.call("chat_create_room", create.encode()).await;
		assert_eq!(alice.write("a2", "legacy", None), NativeChatSendRoute::MessagePosted);

		alice.execution.stop_ws_bridge();
		bob.execution.stop_ws_bridge();
	});
}

/// The app drops its host runtime and builds the next one on the chat store
/// it keeps open for the whole process. The next runtime's Worker registers
/// the room again and takes the user's messages, and the runtime that stopped
/// takes none.
#[test]
fn a_runtime_built_on_a_store_another_runtime_used_takes_its_user_actions() {
	let rt = tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.expect("test runtime");
	rt.block_on(async {
		let mut first = Device::open().await;
		assert_eq!(first.write("m1", "hello", None), NativeChatSendRoute::UserAction);
		first.take_user_action().await;
		first.status_becomes("m1", ChatMessageStatus::Sent).await;
		let (dir, store) = first.stop();

		let mut next = Device::on_store(dir, store).await;
		let route = next.write("m2", "again", None);
		let request = next.take_user_action().await;
		next.status_becomes("m2", ChatMessageStatus::Sent).await;

		let ChatUserAction::NewMessage { message_id, .. } = request.action else {
			panic!("the user sent a message: {request:?}");
		};
		assert_eq!((route, message_id.as_deref()), (NativeChatSendRoute::UserAction, Some("m2")));
	});
}

#[test]
fn replacing_the_session_keeps_the_verdict_and_only_resumes_sends_for_the_original_account() {
	let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
	rt.block_on(async {
		let mut device = Device::open().await;
		assert_eq!(device.write("m1", "original", None), NativeChatSendRoute::UserAction);
		device.take_user_action().await;
		device.status_becomes("m1", ChatMessageStatus::Sent).await;
		assert_eq!(device.write("m2", "in flight", None), NativeChatSendRoute::UserAction);
		let (_, answer) = device.receive_user_action().await;
		device
			.store
			.edit_user_message(
				ProductId::for_test(PRODUCT),
				device.room_id.clone(),
				"m1".into(),
				"queued edit".into(),
				None,
			)
			.await
			.unwrap();
		assert_eq!(device.write("m3", "queued", None), NativeChatSendRoute::UserAction);

		device.host.activate_local_session(vec![8; 32], None).unwrap();
		assert_eq!(device.write("m4", "new session", None), NativeChatSendRoute::UserAction);
		device.worker.send(answer).await.unwrap();

		let next = device.take_user_action().await;
		assert!(
			matches!(next.action, ChatUserAction::NewMessage { message_id: Some(id), .. } if id == "m4"),
			"the new session receives only its own message"
		);
		device.status_becomes("m4", ChatMessageStatus::Sent).await;
		assert_eq!(device.message("m1").body, ChatMessageBody::Text { text: "original".into() });
		assert_eq!(device.message("m2").status, ChatMessageStatus::Sent);
		assert!(device.messages().iter().all(|row| row.message_id != "m3"), "the draft is private");
		device.host.activate_local_session(vec![7; 32], None).unwrap();
		let resumed = device.take_user_action().await;
		assert!(
			matches!(resumed.action, ChatUserAction::NewMessage { message_id: Some(id), .. } if id == "m3"),
			"only the unsent message resumes, not the earlier edit or acknowledged message"
		);
		device.status_becomes("m3", ChatMessageStatus::Sent).await;
	});
}

#[test]
fn a_still_bound_worker_cannot_clear_the_next_runtimes_registration() {
	let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
	rt.block_on(async {
		let mut first = Device::open().await;
		let mut next = Device::on_store(tempfile::tempdir().unwrap(), first.store.clone()).await;
		assert!(
			first.create_room().await.is_err(),
			"the replaced Worker cannot redeclare the room"
		);
		first.host.shutdown_product_workers();
		assert_eq!(next.write("m1", "hello", None), NativeChatSendRoute::UserAction);
		next.take_user_action().await;
		next.status_becomes("m1", ChatMessageStatus::Sent).await;
		next.host.shutdown_product_workers();
		assert_eq!(next.write("m2", "again", None), NativeChatSendRoute::MessagePosted);
	});
}
