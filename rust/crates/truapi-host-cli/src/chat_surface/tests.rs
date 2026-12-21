use std::{sync::Mutex, time::Duration};

use futures::channel::mpsc;
use parity_scale_codec::Encode;
use tokio::io::DuplexStream;
use tokio_tungstenite::tungstenite::protocol::Role;
use truapi::{
	Spawner,
	chat_store::{PendingChatUserAction, ProductRoomRoutes, UserActionRegistration},
	host_logic::{
		chat_rooms::{ChatOutboxStep, ChatUserActionVerdict},
		session::{SessionInfo, SessionState},
	},
	latest::{
		ChatFeedUpdate, ChatMessage, ChatMessageOrigin, ChatRoomActivity, ChatRoomPreview,
		ChatUserAction, HostChatCreateRoomRequest, HostChatDeleteRoomRequest,
		HostChatSetRoomPreviewRequest, HostChatUpdateFeedRequest,
	},
	platform::{ChatFeedOutcome, ChatPlatform, ChatRoomChangeOutcome, ProductContext},
};

use super::*;
use crate::transcript::Transcript;

/// Records what a worker connection was handed.
#[derive(Default)]
struct FakeWorker {
	received: Mutex<Vec<HostChatActionSubscribeItem>>,
}

impl FakeWorker {
	fn received(&self) -> Vec<HostChatActionSubscribeItem> {
		self.received.lock().expect("not poisoned").clone()
	}
}

fn product() -> ProductContext {
	ProductContext::new(ProductId::for_test("chat.dot"))
}

/// No transcript, as when `TRUAPI_CHAT_LOG` is not set.
fn unlogged() -> ChatLog {
	ChatLog::new(Transcript::new(None, "chat"))
}

/// A page over a store that holds the room `daily` of [`product`]. `actions`
/// takes the user actions the store hands to the core, as the core does.
struct Fixture {
	chat: DevChatStore,
	page: Arc<ChatSurface>,
	owner: i64,
	session: Arc<SessionState>,
	actions: mpsc::UnboundedReceiver<PendingChatUserAction>,
}

impl Fixture {
	async fn new() -> Self {
		Self::with_log(unlogged()).await
	}

	async fn with_log(log: ChatLog) -> Self {
		let chat = DevChatStore::open(log).await.expect("the store opens");
		let (sender, actions) = mpsc::unbounded();
		let session = SessionState::new();
		session.set_session(account([7; 32]));
		let owner = chat.store().install_user_actions(
			Box::new(move |action| {
				sender.unbounded_send(action).expect("the fixture keeps the receiver");
				None
			}),
			session.clone(),
			ProductRoomRoutes::default(),
		);
		assert!(chat.platform().bind(Arc::new(chat.store().for_worker(owner))), "one owner");
		create_room(chat.store(), &product(), "daily").await;
		let page = ChatSurface::new(&chat, None, product().product_id);
		Self { chat, page, owner, session, actions }
	}

	fn store(&self) -> &SqliteChatStore {
		self.page.store()
	}

	async fn changes(&self, shown: &mut Shown) -> Result<Vec<Value>, ChatStoreError> {
		let revision = self.store().commit_revision().await?;
		self.page.changes(shown, revision).await
	}

	async fn register(&self, room_id: &str) {
		let registered = self
			.store()
			.register_user_actions(&product().product_id, room_id, self.owner)
			.await
			.expect("the store registers the room");
		assert_eq!(registered, UserActionRegistration::Registered);
	}

	/// The user actions the core was handed so far.
	fn sent(&mut self) -> Vec<ChatUserAction> {
		std::iter::from_fn(|| self.actions.try_recv().ok())
			.map(|action| action.request.action)
			.collect()
	}

	async fn messages(&self, room_id: &str) -> Vec<NativeChatMessage> {
		self.store()
			.messages(&product().product_id, room_id, None, None)
			.await
			.expect("the store reads the room")
	}
}

async fn create_room(store: &SqliteChatStore, product: &ProductContext, room_id: &str) {
	let request = HostChatCreateRoomRequest {
		room_id_source: room_id.to_owned(),
		name: room_id.to_owned(),
		icon: None,
		config: ChatRoomConfig::default(),
	};
	store
		.create_chat_room(product, room_id.to_owned(), request)
		.await
		.expect("a new room");
}

/// The product posts `message_id` into `room_id` with a feed update.
async fn product_message(store: &SqliteChatStore, room_id: &str, message_id: &str) {
	feed_message(store, &product(), room_id, message_id).await;
}

/// `product` posts `message_id` into its room `room_id` with a feed update.
async fn feed_message(
	store: &dyn ChatPlatform,
	product: &ProductContext,
	room_id: &str,
	message_id: &str,
) {
	let update = ChatFeedUpdate::New(ChatMessage {
		message_id: message_id.to_owned(),
		origin: ChatMessageOrigin { participant_id: "product".to_owned() },
		timestamp: 1,
		body: ChatMessageBody::Text { text: message_id.to_owned() },
		status: ChatMessageStatus::Sent,
		reply: None,
		edited_at: None,
		reactions: Vec::new(),
		request: false,
	});
	let request = HostChatUpdateFeedRequest { room_id: room_id.to_owned(), update };
	let outcome = store.update_chat_feed(product, request, true).await.expect("no host failure");
	assert_eq!(outcome, ChatFeedOutcome::Applied);
}

fn attach(page: &Arc<ChatSurface>) -> (Arc<FakeWorker>, WorkerAttachment) {
	let worker = Arc::new(FakeWorker::default());
	let sink = worker.clone();
	let attachment = page.attach_worker(move |item| {
		sink.received.lock().expect("not poisoned").push(item);
		Ok(())
	});
	(worker, attachment)
}

/// The reply to one operation after selecting its room.
async fn apply(page: &Arc<ChatSurface>, op: Value) -> Value {
	let (later, _answers) = mpsc::unbounded();
	let mut open = page.open_room(op["roomId"].as_str().unwrap().to_owned()).await.ok();
	page.apply(&op.to_string(), &mut open, &later)
		.await
		.expect("the operation is answered")
}

fn posted(text: &str) -> HostChatActionSubscribeItem {
	HostChatActionSubscribeItem {
		room_id: "daily".to_owned(),
		peer: "native".to_owned(),
		payload: ChatActionPayload::MessagePosted(ChatMessageContent::Text {
			text: text.to_owned(),
		}),
	}
}

/// A page socket served by `page`.
async fn connect(
	page: &Arc<ChatSurface>,
) -> (WebSocketStream<DuplexStream>, tokio::task::JoinHandle<Result<()>>) {
	let (page_end, host_end) = tokio::io::duplex(1 << 16);
	let served = Arc::clone(page);
	let server = tokio::spawn(async move {
		let ws = WebSocketStream::from_raw_socket(host_end, Role::Server, None).await;
		served.serve_ws(ws).await
	});
	let socket = WebSocketStream::from_raw_socket(page_end, Role::Client, None).await;
	(socket, server)
}

async fn send(socket: &mut WebSocketStream<DuplexStream>, op: Value) -> Result<()> {
	socket.send(Message::Text(op.to_string())).await?;
	Ok(())
}

/// Frames from the page socket until `done` holds for the ones read so far.
async fn frames_until<S: AsyncRead + AsyncWrite + Unpin>(
	socket: &mut WebSocketStream<S>,
	done: impl Fn(&[Value]) -> bool,
) -> Result<Vec<Value>> {
	let mut frames = Vec::new();
	while !done(&frames) {
		match tokio::time::timeout(Duration::from_secs(2), socket.next()).await? {
			Some(Ok(Message::Text(text))) => frames.push(serde_json::from_str(&text)?),
			other => anyhow::bail!("expected a frame, got {other:?}"),
		}
	}
	Ok(frames)
}

fn has(frames: &[Value], kind: &str, key: &str, value: &Value) -> bool {
	frames.iter().any(|frame| frame["kind"] == kind && frame[key] == *value)
}

#[test]
fn the_page_is_offered_only_for_tcp_endpoints() {
	assert_eq!(page_url("ws://127.0.0.1:9955").as_deref(), Some("http://127.0.0.1:9955/chat"));
	assert_eq!(page_url("ws+unix:/tmp/truapi/frames.sock"), None);
}

#[test]
fn page_ops_parse_by_their_op_tag() {
	let parse = |text: &str| serde_json::from_str::<PageOp>(text).ok();
	assert_eq!(
		parse(r#"{"op":"post","reqId":3,"roomId":"r","text":" hi ","replyTo":"m1"}"#),
		Some(PageOp::Post {
			req_id: 3,
			room_id: "r".to_owned(),
			text: " hi ".to_owned(),
			reply_to: Some("m1".to_owned()),
		})
	);
	assert_eq!(
		parse(
			r#"{"op":"react","reqId":1,"roomId":"r","messageId":"m","emoji":"+1","placed":false}"#
		),
		Some(PageOp::React {
			req_id: 1,
			room_id: "r".to_owned(),
			message_id: "m".to_owned(),
			emoji: "+1".to_owned(),
			placed: false,
		})
	);
	assert_eq!(
		parse(r#"{"op":"open","roomId":"r"}"#),
		Some(PageOp::Open { room_id: "r".to_owned() })
	);
	assert_eq!(
		parse(r#"{"op":"jump","reqId":4,"roomId":"r","messageId":"m"}"#),
		Some(PageOp::Jump { req_id: 4, room_id: "r".to_owned(), message_id: "m".to_owned() })
	);
	assert_eq!(
		parse(r#"{"op":"older","reqId":5,"roomId":"r"}"#),
		Some(PageOp::Older { req_id: 5, room_id: "r".to_owned() })
	);
	assert!(parse(r#"{"op":"post","roomId":"r"}"#).is_none());
	assert!(parse(r#"{"op":"nope","roomId":"r"}"#).is_none());
}

/// In a room the product did not register, the host tells the product of a
/// message of the user, with peer `native`, as iOS and Android do. The core
/// sends nothing, so the product hears of it once.
#[tokio::test]
async fn a_post_in_an_unregistered_room_reaches_every_worker_as_message_posted() {
	let mut fixture = Fixture::new().await;
	let (first, _first) = attach(&fixture.page);
	let (second, _second) = attach(&fixture.page);

	let reply =
		apply(&fixture.page, json!({"op":"post","reqId":7,"roomId":"daily","text":" gm\n"})).await;

	assert_eq!(
		(&reply["kind"], &reply["reqId"], &reply["ok"]["route"], &reply["ok"]["workers"]),
		(&json!("answer"), &json!(7), &json!("MessagePosted"), &json!(2))
	);
	assert_eq!(
		(first.received(), second.received()),
		(vec![posted(" gm\n")], vec![posted(" gm\n")])
	);
	let stored: Vec<_> = fixture
		.messages("daily")
		.await
		.into_iter()
		.map(|message| (message.origin.participant_id, message.body, message.status))
		.collect();
	assert_eq!(
		stored,
		[(
			"user".to_owned(),
			ChatMessageBody::Text { text: " gm\n".to_owned() },
			ChatMessageStatus::Sent
		)]
	);
	assert!(fixture.sent().is_empty());
}

#[tokio::test]
async fn a_committed_post_reaches_only_its_original_worker_after_redeclaration() -> Result<()> {
	let fixture = Fixture::new().await;
	let (original, _original) = attach(&fixture.page);
	let mut open = Some(fixture.page.open_room("daily".into()).await.unwrap());
	let (later, _answers) = mpsc::unbounded();
	let mut revisions = fixture.store().observe_revisions();
	revisions.next().await.expect("initial revision")?;
	let post = r#"{"op":"post","roomId":"daily","reqId":7,"text":"hello"}"#;
	let mut pending = std::pin::pin!(fixture.page.apply(post, &mut open, &later));
	let first = futures::poll!(&mut pending);
	tokio::time::timeout(Duration::from_secs(2), revisions.next())
		.await?
		.expect("post commit")?;
	create_room(fixture.store(), &product(), "daily").await;
	let (next, _next) = attach(&fixture.page);
	let reply = match first {
		std::task::Poll::Ready(reply) => reply,
		std::task::Poll::Pending => pending.await,
	};
	assert_eq!(reply.unwrap()["ok"]["workers"], 1);
	assert_eq!((original.received(), next.received()), (vec![posted("hello")], Vec::new()));
	Ok(())
}

/// In a room the product registered, the core sends the message as a user
/// action, under the id the store gave it and quoting the id the product
/// knows. The host posts nothing, so the product hears of it once.
#[tokio::test]
async fn a_post_in_a_registered_room_goes_to_the_product_as_a_user_action() {
	let mut fixture = Fixture::new().await;
	let (worker, _attachment) = attach(&fixture.page);
	product_message(fixture.store(), "daily", "welcome").await;
	fixture.register("daily").await;

	let reply = apply(
		&fixture.page,
		json!({"op":"post","reqId":3,"roomId":"daily","text":"hi","replyTo":"welcome"}),
	)
	.await;

	let message = &reply["ok"]["message"];
	assert_eq!(
		(&reply["ok"]["route"], &reply["ok"]["workers"], &message["status"], &message["replyTo"]),
		(&json!("UserAction"), &Value::Null, &json!("Preparing"), &json!("welcome"))
	);
	assert!(worker.received().is_empty());
	assert_eq!(
		fixture.sent(),
		[ChatUserAction::NewMessage {
			body: ChatMessageBody::Text { text: "hi".to_owned() },
			reply_to: Some("welcome".to_owned()),
			message_id: message["messageId"].as_str().map(str::to_owned),
			timestamp: message["timestamp"].as_u64(),
		}]
	);
}

/// The user edits and reacts in a room the host keeps as on a phone: the
/// store keeps the change, and the core sends it to a product that
/// registered the room.
#[tokio::test]
async fn edits_and_reactions_of_the_user_are_kept_and_sent_to_a_registered_product() {
	let mut fixture = Fixture::new().await;
	product_message(fixture.store(), "daily", "welcome").await;
	fixture.register("daily").await;
	let posted =
		apply(&fixture.page, json!({"op":"post","reqId":1,"roomId":"daily","text":"hi"})).await;
	let id = posted["ok"]["message"]["messageId"].as_str().expect("an id").to_owned();
	assert_eq!(fixture.sent().len(), 1, "the core sends the message");

	let edit = apply(
		&fixture.page,
		json!({"op":"edit","reqId":2,"roomId":"daily","messageId":id,"text":"hello"}),
	)
	.await;
	let react = apply(
		&fixture.page,
		json!({"op":"react","reqId":3,"roomId":"daily","messageId":"welcome","emoji":"👍","placed":true}),
	)
	.await;

	assert_eq!(
		(&edit["ok"]["message"]["body"], &react["ok"]),
		(&json!({"type":"Text","text":"hello"}), &json!({"type":"Reacted"}))
	);
	assert_eq!(
		fixture.sent(),
		[
			ChatUserAction::EditMessage {
				message_id: id,
				body: ChatMessageBody::Text { text: "hello".to_owned() },
			},
			ChatUserAction::ReactionPlaced {
				message_id: "welcome".to_owned(),
				emoji: "👍".to_owned(),
			},
		]
	);
	let reacted = fixture.messages("daily").await.into_iter().find(|m| m.message_id == "welcome");
	assert_eq!(
		reacted.map(|message| message.reactions.iter().any(|reaction| reaction.reacted_by_user)),
		Some(true)
	);
}

/// What the user saw is kept in the store, and the core tells a registered
/// product of each message of another participant that the user now saw.
#[tokio::test]
async fn seen_marks_the_room_seen_through_the_newest_message_on_screen() {
	let mut fixture = Fixture::new().await;
	product_message(fixture.store(), "daily", "m1").await;
	product_message(fixture.store(), "daily", "m2").await;
	fixture.register("daily").await;

	let reply =
		apply(&fixture.page, json!({"op":"seen","reqId":5,"roomId":"daily","messageId":"m2"}))
			.await;

	assert_eq!(reply["ok"], json!({"type":"Seen","messages":2}));
	assert_eq!(
		fixture.sent(),
		[
			ChatUserAction::Seen { message_id: "m1".to_owned() },
			ChatUserAction::Seen { message_id: "m2".to_owned() },
		]
	);
	let unread: Vec<_> = fixture.messages("daily").await.into_iter().map(|m| m.unread).collect();
	assert_eq!(unread, [false, false]);
}

/// The page shows a refusal of the product in the room the user has open,
/// with the reason the product gave, and the message as failed.
#[tokio::test]
async fn a_refusal_of_the_product_reaches_the_open_room() -> Result<()> {
	let mut fixture = Fixture::new().await;
	fixture.register("daily").await;
	let (mut socket, server) = connect(&fixture.page).await;
	frames_until(&mut socket, |frames| !frames.is_empty()).await?;

	send(&mut socket, json!({"op":"open","roomId":"daily"})).await?;
	send(&mut socket, json!({"op":"post","reqId":1,"roomId":"daily","text":"hi"})).await?;
	let frames =
		frames_until(&mut socket, |frames| has(frames, "answer", "reqId", &json!(1))).await?;
	let answer = frames.iter().find(|frame| frame["kind"] == "answer").expect("the answer");
	let id = answer["ok"]["message"]["messageId"].clone();
	let posted: Vec<_> = frames.iter().filter(|frame| frame["kind"] == "message").collect();
	assert_eq!(posted.len(), 1, "the post reaches the page before its answer");
	assert_eq!(posted[0]["message"]["messageId"], id);
	let action = fixture.actions.try_recv().expect("the core sends the message");
	let verdict = ChatUserActionVerdict::Refused {
		reason: "the product refused the action",
		product_reason: ProductReason::new("Not now"),
	};
	fixture.store().settle_user_action(action, verdict).await?;

	let frames = frames_until(&mut socket, |frames| {
		has(frames, "refusal", "messageId", &id) &&
			frames.iter().any(|frame| {
				frame["kind"] == "message" &&
					frame["message"]["messageId"] == id &&
					frame["message"]["status"] == "Failed"
			})
	})
	.await?;
	let refusal = frames.iter().find(|frame| frame["kind"] == "refusal").expect("the refusal");
	assert_eq!(
		frames.iter().filter(|frame| frame["kind"] == "message").count(),
		1,
		"only the settlement changes the message after the post answer"
	);
	assert_eq!(
		refusal,
		&json!({"kind":"refusal","roomId":"daily","messageId":id,"action":"Message","reason":"Not now"})
	);

	socket.close(None).await?;
	tokio::time::timeout(Duration::from_secs(1), server).await???;
	Ok(())
}

#[tokio::test]
async fn commits_during_the_snapshot_reach_the_page_without_another_write() -> Result<()> {
	use tokio::io::{AsyncBufReadExt, BufReader};

	let fixture = Fixture::new().await;
	let (peer, stream) = tokio::io::duplex(8);
	let mut peer = BufReader::new(peer);
	let page = fixture.page.clone();
	let server = tokio::spawn(async move {
		let socket = WebSocketStream::from_raw_socket(stream, Role::Server, None).await;
		page.serve_ws(socket).await
	});
	// The snapshot cannot fit in the pipe. Keep its first bytes for the client.
	tokio::time::timeout(Duration::from_secs(2), peer.fill_buf()).await??;
	let platform = fixture.chat.platform();
	for id in ["first", "second"] {
		feed_message(platform.as_ref(), &product(), "daily", id).await;
	}
	let mut socket = WebSocketStream::from_raw_socket(peer, Role::Client, None).await;
	let frames = frames_until(&mut socket, |frames| {
		frames.iter().any(|frame| frame["message"]["messageId"] == "second")
	})
	.await?;
	assert_eq!(frames[0]["messages"], json!([]));
	let ids: Vec<_> = frames
		.iter()
		.filter_map(|frame| frame["message"]["messageId"].as_str())
		.collect();
	assert_eq!(ids, ["first", "second"]);
	fixture.store().close().await?;
	tokio::time::timeout(Duration::from_secs(2), server).await???;
	Ok(())
}

/// The page follows what the product does in the store: a new message, a
/// preview that pins the room, and the deletion of the room.
#[tokio::test]
async fn the_page_follows_what_the_product_changes() -> Result<()> {
	let fixture = Fixture::new().await;
	let (mut socket, server) = connect(&fixture.page).await;
	let snapshot = frames_until(&mut socket, |frames| !frames.is_empty()).await?.remove(0);
	assert_eq!(
		(&snapshot["kind"], &snapshot["rooms"][0]["roomId"]),
		(&json!("snapshot"), &json!("daily"))
	);

	product_message(fixture.store(), "daily", "welcome").await;
	let frames =
		frames_until(&mut socket, |frames| has(frames, "message", "roomId", &json!("daily")))
			.await?;
	let message = frames.iter().find(|frame| frame["kind"] == "message").expect("the message");
	assert_eq!(
		(&message["message"]["messageId"], &message["message"]["origin"]),
		(&json!("welcome"), &json!("product"))
	);

	let preview = ChatRoomPreview {
		timestamp: None,
		badge: None,
		last_message: None,
		last_reaction: None,
		unseen_reactions: 0,
		pinned: true,
		activity: Some(ChatRoomActivity { text: "Ben is typing".to_owned(), ongoing: true }),
	};
	let request = HostChatSetRoomPreviewRequest { room_id: "daily".to_owned(), preview };
	let applied = fixture.store().set_chat_room_preview(&product(), request).await?;
	assert_eq!(applied, ChatRoomChangeOutcome::Applied);
	let frames = frames_until(&mut socket, |frames| {
		frames
			.iter()
			.any(|frame| frame["kind"] == "rooms" && frame["rooms"][0]["list"]["pinned"] == true)
	})
	.await?;
	let rooms = frames.iter().rev().find(|frame| frame["kind"] == "rooms").expect("the rooms");
	assert_eq!(
		rooms["rooms"][0]["list"]["activity"],
		json!({"text":"Ben is typing","ongoing":true})
	);

	let request = HostChatDeleteRoomRequest { room_id: "daily".to_owned() };
	fixture.store().delete_chat_room(&product(), request).await?;
	frames_until(&mut socket, |frames| {
		frames
			.iter()
			.any(|frame| frame["kind"] == "rooms" && frame["rooms"] == json!([]))
	})
	.await?;

	socket.close(None).await?;
	tokio::time::timeout(Duration::from_secs(1), server).await???;
	Ok(())
}

/// The store can hold the rooms of another product, even a room of the same
/// id. The page shows and changes the rooms of its own product only.
#[tokio::test]
async fn the_page_shows_and_acts_on_the_rooms_of_its_product_only() -> Result<()> {
	let fixture = Fixture::new().await;
	let other = ProductContext::new(ProductId::for_test("other.dot"));
	create_room(fixture.store(), &other, "daily").await;
	create_room(fixture.store(), &other, "elsewhere").await;
	let (mut socket, server) = connect(&fixture.page).await;

	let snapshot = frames_until(&mut socket, |frames| !frames.is_empty()).await?.remove(0);
	let rooms: Vec<_> = snapshot["rooms"]
		.as_array()
		.into_iter()
		.flatten()
		.map(|room| room["roomId"].clone())
		.collect();
	assert_eq!(rooms, [json!("daily")]);

	let elsewhere =
		apply(&fixture.page, json!({"op":"post","reqId":1,"roomId":"elsewhere","text":"hi"})).await;
	let daily =
		apply(&fixture.page, json!({"op":"post","reqId":2,"roomId":"daily","text":"hi"})).await;

	assert_eq!(
		(&elsewhere["kind"], &elsewhere["reqId"], &daily["kind"]),
		(&json!("error"), &json!(1), &json!("answer"))
	);
	assert_eq!(fixture.messages("daily").await.len(), 1);
	let theirs = fixture.store().messages(&other.product_id, "daily", None, None).await?;
	assert!(theirs.is_empty(), "the post lands in the room of the page's product");
	socket.close(None).await?;
	tokio::time::timeout(Duration::from_secs(1), server).await???;

	// What the other product does to its rooms of the same ids changes
	// nothing the page draws, so the page sends no frame for it.
	let mut shown = Shown::default();
	fixture.changes(&mut shown).await?;
	let nothing = Vec::<Value>::new();
	feed_message(fixture.store(), &other, "daily", "theirs").await;
	assert_eq!(fixture.changes(&mut shown).await?, nothing, "a message of the other product");
	let preview = ChatRoomPreview {
		timestamp: None,
		badge: None,
		last_message: None,
		last_reaction: None,
		unseen_reactions: 0,
		pinned: true,
		activity: None,
	};
	let request = HostChatSetRoomPreviewRequest { room_id: "daily".to_owned(), preview };
	fixture.store().set_chat_room_preview(&other, request).await?;
	assert_eq!(fixture.changes(&mut shown).await?, nothing, "a preview of the other product");
	for room_id in ["elsewhere", "daily"] {
		let request = HostChatDeleteRoomRequest { room_id: room_id.to_owned() };
		fixture.store().delete_chat_room(&other, request).await?;
		assert_eq!(fixture.changes(&mut shown).await?, nothing, "{room_id} of the other product");
	}

	product_message(fixture.store(), "daily", "mine").await;
	let frames = fixture.changes(&mut shown).await?;
	assert!(
		frames
			.iter()
			.any(|frame| frame["kind"] == "message" && frame["message"]["messageId"] == "mine"),
		"a message of the page's own product reaches the page: {frames:?}"
	);
	Ok(())
}

#[tokio::test]
async fn replacing_a_room_closes_its_subscription_and_rejects_a_late_post() -> Result<()> {
	let fixture = Fixture::new().await;
	let (worker, _attachment) = attach(&fixture.page);
	let mut open = Some(fixture.page.open_room("daily".into()).await.unwrap());
	let closed = json!({"kind":"roomClosed", "roomId":"daily"});
	create_room(fixture.store(), &product(), "daily").await;
	let event = tokio::time::timeout(Duration::from_secs(2), next_open_event(&mut open)).await?;
	assert_eq!(event, closed);
	assert!(open.is_none(), "the old refusal subscription must end even when the id stays");

	open = Some(fixture.page.open_room("daily".into()).await.unwrap());
	fixture.store().delete_room(&product().product_id, "daily").await?;
	create_room(fixture.store(), &product(), "daily").await;
	let (later, _answers) = mpsc::unbounded();
	let post = r#"{"op":"post","roomId":"daily","reqId":1,"text":"late"}"#;
	assert_eq!(fixture.page.apply(post, &mut open, &later).await, Some(closed));
	assert!(worker.received().is_empty(), "the replacement Worker gets no stale action");
	assert!(fixture.messages("daily").await.is_empty(), "the replacement room starts empty");
	Ok(())
}

#[tokio::test]
async fn a_late_operation_cannot_change_the_previous_room() {
	let fixture = Fixture::new().await;
	create_room(fixture.store(), &product(), "second").await;
	let (worker, _attachment) = attach(&fixture.page);
	let (later, _answers) = mpsc::unbounded();
	let mut open = None;
	for room_id in ["daily", "second"] {
		let op = json!({"op":"open","roomId":room_id});
		assert_eq!(fixture.page.apply(&op.to_string(), &mut open, &later).await, None);
	}
	let stale = json!({"op":"post","roomId":"daily","reqId":9,"text":"late"});
	let answer = fixture.page.apply(&stale.to_string(), &mut open, &later).await;
	assert_eq!(answer, Some(error_reply(Some(9), "room is no longer open".to_owned())));
	assert!(worker.received().is_empty(), "no Worker receives a stale post");
	assert!(fixture.messages("daily").await.is_empty(), "the post is not stored");
	let unknown = json!({"op":"open","roomId":"missing"});
	let error = fixture.page.apply(&unknown.to_string(), &mut open, &later).await.unwrap();
	assert_eq!((&error["kind"], &error["roomId"]), (&json!("error"), &json!("missing")));
	assert!(open.is_none(), "a failed open leaves no refusal subscription behind");
	let answer = fixture.page.apply(&stale.to_string(), &mut open, &later).await;
	assert_eq!(answer, Some(error_reply(Some(9), "room is not open".to_owned())));
	assert!(
		fixture.messages("daily").await.is_empty(),
		"a failed open cannot restore the old room"
	);
}

#[tokio::test]
async fn an_unknown_room_or_message_is_refused_before_any_worker_sees_it() {
	let mut fixture = Fixture::new().await;
	let (worker, _attachment) = attach(&fixture.page);

	for op in [
		json!({"op":"post","reqId":1,"roomId":"nope","text":"hi"}),
		json!({"op":"react","reqId":2,"roomId":"nope","messageId":"m1","emoji":"+1","placed":true}),
		json!({"op":"seen","reqId":3,"roomId":"nope","messageId":"m1"}),
		json!({"op":"post","reqId":4,"roomId":"daily","text":"hi","replyTo":"missing"}),
	] {
		let reply = apply(&fixture.page, op.clone()).await;
		assert_eq!((&reply["kind"], &reply["reqId"]), (&json!("error"), &op["reqId"]), "{op}");
	}
	let (later, _answers) = mpsc::unbounded();
	let malformed = fixture
		.page
		.apply("{", &mut None, &later)
		.await
		.expect("a malformed op is answered");
	assert_eq!((&malformed["kind"], &malformed["reqId"]), (&json!("error"), &Value::Null));
	assert!(worker.received().is_empty());
	assert!(fixture.messages("daily").await.is_empty());
	assert!(fixture.sent().is_empty());
}

/// Zero tells the person nobody is listening, which is what they need to know
/// when a reply never comes.
#[tokio::test]
async fn delivered_counts_only_live_workers() {
	let fixture = Fixture::new().await;
	let post = || json!({"op":"post","reqId":1,"roomId":"daily","text":"hi"});
	assert_eq!(apply(&fixture.page, post()).await["ok"]["workers"], 0);

	let (kept, _kept) = attach(&fixture.page);
	let (gone, attachment) = attach(&fixture.page);
	drop(attachment);
	assert_eq!(apply(&fixture.page, post()).await["ok"]["workers"], 1);
	assert_eq!((kept.received().len(), gone.received().len()), (1, 0));
	assert_eq!(fixture.page.connected_workers(), 1);

	let _closed = fixture.page.attach_worker(|_| Err(ProductRuntimeError::Closed));
	assert_eq!(apply(&fixture.page, post()).await["ok"]["workers"], 1);
	assert_eq!(kept.received().len(), 2, "the surviving Worker gets each message once");
	let _denied = fixture.page.attach_worker(|_| Err(ProductRuntimeError::Denied));
	let reply = apply(&fixture.page, post()).await;
	assert_eq!(
		(&reply["kind"], &reply["message"]),
		(&json!("error"), &json!(ProductRuntimeError::Denied.to_string()))
	);
}

#[tokio::test]
async fn the_page_boots_the_worker_only_when_a_bundle_is_configured() -> Result<()> {
	let chat = DevChatStore::open(unlogged()).await?;
	let page =
		|bundle: Option<PathBuf>| ChatSurface::new(&chat, bundle, product().product_id).page();

	let without = page(None);
	assert!(!without.contains(WORKER_BOOT_MARKER));
	assert!(!without.contains(WORKER_BUNDLE_PATH));

	let with = page(Some(PathBuf::from("/tmp/index.js")));
	assert!(!with.contains(WORKER_BOOT_MARKER));
	assert!(with.contains(r#"<script src="/worker/bootstrap.js"></script>"#));
	assert!(with.contains(r#"<script type="module" src="/worker/index.js"></script>"#));
	Ok(())
}

#[tokio::test]
async fn the_worker_bundle_is_read_from_disk_on_every_request() -> Result<()> {
	let chat = DevChatStore::open(unlogged()).await?;
	let surface = |bundle: Option<PathBuf>| ChatSurface::new(&chat, bundle, product().product_id);
	assert!(surface(None).worker_bundle().is_err());

	let bundle = tempfile::NamedTempFile::new()?;
	let page = surface(Some(bundle.path().to_path_buf()));
	std::fs::write(bundle.path(), "first")?;
	assert_eq!(page.worker_bundle().as_deref(), Ok("first"));
	std::fs::write(bundle.path(), "second")?;
	assert_eq!(page.worker_bundle().as_deref(), Ok("second"));
	Ok(())
}

#[tokio::test]
async fn takeover_ends_a_page_blocked_writing_its_snapshot() -> Result<()> {
	use tokio::io::AsyncReadExt;

	let fixture = Fixture::new().await;
	let (mut peer, stream) = tokio::io::duplex(8);
	let page = fixture.page.clone();
	let server = tokio::spawn(async move {
		let socket = WebSocketStream::from_raw_socket(stream, Role::Server, None).await;
		page.serve_ws(socket).await
	});
	tokio::time::timeout(Duration::from_secs(2), peer.read_u8()).await??;
	fixture.chat.store().install_user_actions(
		Box::new(Some),
		SessionState::new(),
		ProductRoomRoutes::default(),
	);
	tokio::time::timeout(Duration::from_secs(2), server).await???;
	Ok(())
}

#[tokio::test]
async fn worker_and_page_cannot_write_after_takeover_with_or_without_logging() -> Result<()> {
	let transcript = tempfile::NamedTempFile::new()?;
	let logged = ChatLog::new(Transcript::new(Some(transcript.path().to_owned()), "chat"));
	for log in [unlogged(), logged] {
		let fixture = Fixture::with_log(log).await;
		let platform = fixture.chat.platform();
		let database = fixture.chat.store();
		let replacement = database.install_user_actions(
			Box::new(Some),
			SessionState::new(),
			ProductRoomRoutes::default(),
		);
		let request = HostChatDeleteRoomRequest { room_id: "daily".to_owned() };
		let deleted = platform.delete_chat_room(&product(), request).await;
		assert_ne!(deleted, Ok(ChatRoomChangeOutcome::Applied));
		let post = apply(&fixture.page, json!({"op":"post","roomId":"daily","text":"late"})).await;
		assert_eq!(post["kind"], "error");
		assert!(database.owns_user_actions(replacement), "the new runtime retains ownership");
		assert!(database.room(&product().product_id, "daily").await?.is_some(), "room kept");
	}
	assert_eq!(std::fs::read_to_string(transcript.path())?, "");
	Ok(())
}

/// With a log, `dev` writes what the store took from the core and what the
/// user sent from the page, each under the product it belongs to, as the
/// in-memory chat host writes for a battery.
#[tokio::test]
async fn the_log_holds_what_the_store_took_and_what_the_user_sent() -> Result<()> {
	let transcript = tempfile::NamedTempFile::new()?;
	let log = ChatLog::new(Transcript::new(Some(transcript.path().to_path_buf()), "chat"));
	let chat = DevChatStore::open(log).await?;
	assert!(chat.platform().bind(chat.store().clone()), "the test binds the store once");
	let request = HostChatCreateRoomRequest {
		room_id_source: "daily".to_owned(),
		name: "Daily".to_owned(),
		icon: None,
		config: ChatRoomConfig::default(),
	};
	chat.platform()
		.create_chat_room(&product(), "daily".to_owned(), request)
		.await
		.expect("a new room");
	let page = ChatSurface::new(&chat, None, product().product_id);

	let reply = apply(&page, json!({"op":"post","reqId":1,"roomId":"daily","text":"gm"})).await;

	let lines: Vec<Value> = std::fs::read_to_string(transcript.path())?
		.lines()
		.map(serde_json::from_str)
		.collect::<Result<_, _>>()?;
	let seen: Vec<_> = lines
		.iter()
		.map(|line| (&line["kind"], &line["productId"], &line["author"], &line["messageId"]))
		.collect();
	assert_eq!(
		seen,
		[
			(&json!("room"), &json!("chat.dot"), &Value::Null, &Value::Null),
			(
				&json!("message"),
				&json!("chat.dot"),
				&json!("person"),
				&reply["ok"]["message"]["messageId"]
			),
		]
	);
	let body = ChatMessageBody::Text { text: "gm".to_owned() };
	assert_eq!(lines[1]["payload"], hex::encode(body.encode()));
	Ok(())
}

/// Paging, jumps and deletes belong to the core's screen of a
/// room whose product keeps its messages. A room the host stores holds every
/// message, so the page is told why, and nothing reaches the product.
#[tokio::test]
async fn a_room_the_host_stores_takes_no_product_room_operation() {
	let mut fixture = Fixture::new().await;
	let (worker, _attachment) = attach(&fixture.page);
	let mut open = None;
	let (later, mut answers) = mpsc::unbounded();
	let opened = fixture.page.apply(r#"{"op":"open","roomId":"daily"}"#, &mut open, &later).await;
	assert!(opened.is_none(), "opening a room the host stores is not answered");
	assert!(matches!(open, Some(OpenRoom { product: None, .. })), "the page hears its refusals");

	for op in [
		json!({"op":"older","reqId":1,"roomId":"daily"}),
		json!({"op":"newer","reqId":2,"roomId":"daily"}),
		json!({"op":"jump","reqId":3,"roomId":"daily","messageId":"m1"}),
		json!({"op":"reload","reqId":4,"roomId":"daily"}),
		json!({"op":"delete","reqId":5,"roomId":"daily","messageId":"m1"}),
	] {
		let reply = fixture.page.apply(&op.to_string(), &mut open, &later).await.expect("answered");
		assert_eq!((&reply["kind"], &reply["reqId"]), (&json!("error"), &op["reqId"]), "{op}");
	}
	assert!(answers.try_recv().is_err(), "nothing waits for a product");
	assert!(worker.received().is_empty(), "a rejected operation sends no MessagePosted");
	assert!(fixture.sent().is_empty(), "a rejected operation sends no user action");
}

#[tokio::test]
async fn a_stored_room_can_declare_reaction_details_but_a_signed_out_page_cannot_read_them() {
	let fixture = Fixture::new().await;
	let request = HostChatCreateRoomRequest {
		room_id_source: "details".into(),
		name: "Details".into(),
		icon: None,
		config: ChatRoomConfig { product_source: false, reaction_details: true },
	};
	fixture
		.chat
		.platform()
		.create_chat_room(&product(), "details".into(), request)
		.await
		.unwrap();
	let view = fixture.page.view().await.unwrap();
	let room = view.rooms.iter().find(|room| room["roomId"] == "details").unwrap();
	assert_eq!(room["config"], json!({"productSource":false,"reactionDetails":true}));
	let (later, mut answers) = mpsc::unbounded();
	let mut open = Some(fixture.page.open_room("details".into()).await.unwrap());
	let query = r#"{"op":"reactions","reqId":4,"roomId":"details","messageId":"m1"}"#;
	assert_eq!(fixture.page.apply(query, &mut open, &later).await, None);
	let reply = tokio::time::timeout(Duration::from_secs(2), answers.next()).await.unwrap();
	assert_eq!(reply, Some(answer_ok("reactions", 4, json!({"type":"NotAvailable"}))));
	assert_eq!(
		fixture.page.apply(query, &mut None, &later).await,
		Some(error_reply(Some(4), "room is not open".into()))
	);
}

fn account(public_key: [u8; 32]) -> SessionInfo {
	SessionInfo {
		public_key,
		sso: None,
		root_entropy_source: None,
		identity_account_id: None,
		identity_chat_private_key: None,
		peer_device_enc_public_key: None,
		lite_username: None,
		full_username: None,
	}
}

#[tokio::test]
async fn signed_out_sends_do_not_fall_back_or_cross_accounts() -> Result<()> {
	let mut fixture = Fixture::new().await;
	fixture.register("daily").await;
	let (worker, _attachment) = attach(&fixture.page);
	let session = fixture.session.clone();
	session.clear_session();
	let spawner = Spawner::new(tokio::runtime::Handle::current());
	let binding = fixture.store().bind_outbox(session.clone(), &spawner);
	assert!(binding.is_current(), "the signed-out route is bound");
	let post = json!({"op":"post","roomId":"daily","text":"draft"});
	let refused = apply(&fixture.page, post.clone()).await;
	assert_eq!(refused["kind"], "error");
	assert!(fixture.messages("daily").await.is_empty(), "nothing waits for another account");
	session.set_session(account([7; 32]));
	let queued = apply(&fixture.page, post).await;
	let message = &queued["ok"]["message"];
	assert_eq!(message["outbox"], json!({"type":"Sending"}));
	let id = message["messageId"].as_str().expect("a pending message has an id");
	let product = product().product_id;
	let first = fixture.store().outbox_next(&[7; 32], &product, "daily").await?.unwrap();
	let gave_up = ChatOutboxStep::GaveUp { reason: "no answer" };
	fixture
		.store()
		.settle_outbox_action(&product, "daily", first.clone(), gave_up, &Default::default())
		.await?;
	let mut open = Some(fixture.page.open_room("daily".to_owned()).await.unwrap());
	let retry = json!({"op":"retry","reqId":5,"roomId":"daily","messageId":id}).to_string();
	let (later, _answers) = mpsc::unbounded();
	session.clear_session();
	for next in [None, Some(account([8; 32]))] {
		if let Some(next) = next {
			session.set_session(next);
		}
		assert!(fixture.messages("daily").await.is_empty(), "the failure is private");
		let reply = fixture.page.apply(&retry, &mut open, &later).await.unwrap();
		assert_eq!(reply["ok"], json!({"applied":false}));
	}
	session.set_session(account([7; 32]));
	let reply = fixture.page.apply(&retry, &mut open, &later).await.unwrap();
	assert_eq!(reply["ok"], json!({"applied":true}));
	let retried = fixture.store().outbox_next(&[7; 32], &product, "daily").await?.unwrap();
	assert_eq!(retried.action, first.action, "a retry keeps both id and timestamp");
	assert!(worker.received().is_empty(), "no fallback MessagePosted");
	assert!(fixture.sent().is_empty(), "the durable send never uses the single-attempt sink");
	Ok(())
}

#[tokio::test]
async fn failure_actions_require_the_open_room_and_an_applicable_failure() {
	let mut fixture = Fixture::new().await;
	let session = fixture.session.clone();
	let spawner = Spawner::new(tokio::runtime::Handle::current());
	let _binding = fixture.store().bind_outbox(session, &spawner);
	let (worker, _attachment) = attach(&fixture.page);
	let (later, mut answers) = mpsc::unbounded();
	product_message(fixture.store(), "daily", "m1").await;
	create_room(fixture.store(), &product(), "second").await;
	let mut open = Some(fixture.page.open_room("daily".to_owned()).await.unwrap());
	let before = fixture.messages("daily").await;
	for op in ["retry", "sendAsNew", "discard"] {
		let request =
			|room_id| json!({"op":op,"reqId":7,"roomId":room_id,"messageId":"m1"}).to_string();
		let closed = fixture.page.apply(&request("daily"), &mut None, &later).await;
		assert_eq!(closed, Some(error_reply(Some(7), "room is not open".to_owned())));
		let answer = fixture.page.apply(&request("daily"), &mut open, &later).await;
		assert_eq!(answer, Some(answer_ok(op, 7, json!({"applied":false}))));
		let stale = fixture.page.apply(&request("second"), &mut open, &later).await;
		assert_eq!(stale, Some(error_reply(Some(7), "room is no longer open".to_owned())));
	}
	assert_eq!(fixture.messages("daily").await, before);
	assert!(answers.try_recv().is_err(), "an outbox action needs no Worker answer");
	assert!(worker.received().is_empty(), "no extra MessagePosted is sent");
	assert!(fixture.sent().is_empty(), "the CLI must not send a user action itself");
}

#[tokio::test]
async fn stored_messages_keep_delivery_status_separate_from_outbox_failure() {
	let fixture = Fixture::new().await;
	fixture.register("daily").await;
	apply(&fixture.page, json!({"op":"post","roomId":"daily","text":"hi"})).await;
	let mut message = fixture.messages("daily").await.remove(0);
	message.outbox = None;
	let untracked = message_json(&message);
	assert_eq!((&untracked["status"], &untracked["outbox"]), (&json!("Preparing"), &Value::Null));
	message.outbox = Some(ChatOutboxStatus::Sending);
	assert_eq!(message_json(&message)["outbox"], json!({"type":"Sending"}));
	message.status = ChatMessageStatus::Failed;
	for (failure, name, retryable) in
		[(ChatOutboxFailure::GaveUp, "GaveUp", true), (ChatOutboxFailure::Stale, "Stale", false)]
	{
		message.outbox = Some(ChatOutboxStatus::Failed { failure, retryable });
		assert_eq!(
			message_json(&message)["outbox"],
			json!({"type":"Failed","failure":name,"reason":null,"retryable":retryable})
		);
	}
}

/// The page draws the core's window of a room whose product keeps its
/// messages: the messages oldest first, which end pages, whether the product
/// answers, and the line of a quoted message the window does not hold.
#[test]
fn a_window_reaches_the_page_as_the_core_shows_it() {
	use truapi::latest::{ChatReply, ChatReplyPreview};

	let message = ChatMessage {
		message_id: "s-2".to_owned(),
		origin: ChatMessageOrigin { participant_id: "user".to_owned() },
		timestamp: 7,
		body: ChatMessageBody::Text { text: "sure".to_owned() },
		status: ChatMessageStatus::Sent,
		reply: Some(ChatReply {
			message_id: "s-1".to_owned(),
			preview: Some(ChatReplyPreview {
				origin: ChatMessageOrigin { participant_id: "product".to_owned() },
				body: ChatMessageBody::Text { text: "Join?\nTap yes".to_owned() },
			}),
		}),
		edited_at: None,
		reactions: Vec::new(),
		request: false,
	};
	let mut window = NativeProductRoomWindow {
		messages: vec![NativeProductRoomMessage { message, unread: true, outbox: None }],
		older: NativeProductRoomEdge::More,
		newer: NativeProductRoomEdge::End,
		readiness: NativeProductRoomReadiness::Unavailable,
	};

	assert_eq!(
		window_json("kept", &window),
		json!({
			"kind": "window",
			"roomId": "kept",
			"messages": [{
				"messageId": "s-2",
				"origin": "user",
				"timestamp": 7,
				"body": { "type": "Text", "text": "sure" },
				"status": "Sent",
				"outbox": null,
				"replyTo": "s-1",
				"quote": "Join?\nTap yes",
				"editedAt": null,
				"reactions": [],
				"preview": "sure",
				"request": false,
				"unread": true,
			}],
			"older": "More",
			"newer": "End",
			"readiness": "Unavailable",
		})
	);
	window.messages[0].message.status = ChatMessageStatus::Failed;
	window.messages[0].outbox = Some(ChatOutboxStatus::Failed {
		failure: ChatOutboxFailure::Refused { product_reason: ProductReason::new("Read only") },
		retryable: false,
	});
	assert_eq!(
		window_json("kept", &window)["messages"][0]["outbox"],
		json!({"type":"Failed","failure":"Refused","reason":"Read only","retryable":false})
	);
}

/// A refusal is the product's answer, with the reason the person reads; an
/// unknown outcome is neither a success nor a refusal.
#[test]
fn the_outcome_of_an_action_keeps_the_reason_of_a_refusal() {
	assert_eq!(
		[
			outcome_json(NativeProductRoomActionOutcome::Done),
			outcome_json(NativeProductRoomActionOutcome::QuoteUnavailable),
			outcome_json(NativeProductRoomActionOutcome::Refused {
				reason: Some("rooms are read-only today".to_owned()),
			}),
			outcome_json(NativeProductRoomActionOutcome::Unknown),
		],
		[
			json!({ "outcome": "Done" }),
			json!({ "outcome": "QuoteUnavailable" }),
			json!({ "outcome": "Refused", "reason": "rooms are read-only today" }),
			json!({ "outcome": "Unknown" }),
		]
	);
}

/// `TRUAPI_CHAT_LOG` writes what the store took; it must not change what the
/// core reads of a room, which decides where the user's actions go.
#[tokio::test]
async fn the_log_does_not_change_what_the_core_reads_of_a_room() -> Result<()> {
	let transcript = tempfile::NamedTempFile::new()?;
	let log = ChatLog::new(Transcript::new(Some(transcript.path().to_path_buf()), "chat"));
	let mut fixture = Fixture::with_log(log).await;
	fixture.register("daily").await;
	let platform = fixture.chat.platform();

	for room_id in ["daily", "missing"] {
		assert_eq!(
			platform.chat_room(&product(), room_id.to_owned()).await,
			fixture.store().chat_room(&product(), room_id.to_owned()).await,
			"{room_id}"
		);
	}
	let other = ProductContext::new(ProductId::for_test("other.dot"));
	create_room(fixture.store(), &other, "daily").await;
	let (worker, _attachment) = attach(&fixture.page);
	feed_message(platform.as_ref(), &other, "daily", "theirs").await;
	feed_message(platform.as_ref(), &product(), "daily", "ours").await;
	let view = fixture.page.view().await?;
	assert_eq!(view.messages[0].1.len(), 1);
	assert_eq!(view.messages[0].1[0]["messageId"], "ours");
	let post = apply(&fixture.page, json!({"op":"post","roomId":"daily","text":"hi"})).await;
	assert_eq!(post["ok"]["route"], "UserAction");
	assert_eq!(fixture.sent().len(), 1);
	assert!(worker.received().is_empty(), "registration still suppresses MessagePosted");
	let refused = apply(&fixture.page, json!({"op":"post","roomId":"missing","text":"no"})).await;
	assert_eq!(refused["kind"], "error");
	let products: Vec<Value> = std::fs::read_to_string(transcript.path())?
		.lines()
		.map(|line| serde_json::from_str::<Value>(line).unwrap()["productId"].clone())
		.collect();
	assert_eq!(products, [json!("other.dot"), json!("chat.dot"), json!("chat.dot")]);
	Ok(())
}
