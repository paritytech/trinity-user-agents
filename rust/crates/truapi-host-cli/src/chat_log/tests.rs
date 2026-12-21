use super::*;
use serde_json::Value;
use truapi::{
	chat_store::SqliteChatStore,
	latest::{
		ChatMessage, ChatMessageContent, ChatMessageOrigin, ChatMessageStatus, ChatRoomFooter,
		ChatRoomPreview,
	},
	v01::{ChatActionLayout, ChatActions},
};

use crate::transcript::Transcript;

fn product() -> ProductContext {
	ProductContext::new(ProductId::for_test("chat.dot"))
}

/// The lines of the transcript at `path`.
fn lines(path: &std::path::Path) -> Vec<Value> {
	std::fs::read_to_string(path)
		.expect("the transcript is readable")
		.lines()
		.map(|line| serde_json::from_str(line).expect("each line is one JSON object"))
		.collect()
}

fn post(text: ChatMessageContent) -> HostChatPostMessageRequest {
	HostChatPostMessageRequest { room_id: "daily".to_owned(), payload: text, alt: None }
}

/// The transcript holds what the chat store of the core accepted, under the
/// product it came from, and nothing the store refused. A line for a refused
/// request would claim the host kept content it did not keep.
#[tokio::test]
async fn the_transcript_holds_what_the_wrapped_host_accepted() {
	let directory = tempfile::tempdir().expect("a temp directory");
	let store = SqliteChatStore::open(&directory.path().join("chat.sqlite3"))
		.await
		.expect("the store opens");
	let transcript = directory.path().join("chat.jsonl");
	let log = Arc::new(ChatLog::new(Transcript::new(Some(transcript.clone()), "chat")));
	let chat = DevChatPlatform::new(log);
	assert!(chat.bind(Arc::new(store)), "the test binds the store once");
	let product = product();

	let request = HostChatCreateRoomRequest {
		room_id_source: "daily".to_owned(),
		name: "Daily".to_owned(),
		icon: None,
		config: ChatRoomConfig::default(),
	};
	chat.create_chat_room(&product, "daily".to_owned(), request)
		.await
		.expect("a new room");
	let text = ChatMessageContent::Text { text: "gm".to_owned() };
	let posted = chat
		.post_chat_message(&product, post(text))
		.await
		.expect("the store keeps text");
	let actions = ChatMessageContent::Actions(ChatActions {
		text: None,
		actions: Vec::new(),
		layout: ChatActionLayout::Column,
	});
	assert!(
		chat.post_chat_message(&product, post(actions)).await.is_err(),
		"the store of the core keeps no actions message"
	);
	let footer =
		HostChatSetRoomFooterRequest { room_id: "daily".to_owned(), footer: ChatRoomFooter::Empty };
	chat.set_chat_room_footer(&product, footer).await.expect("the room exists");
	let preview = ChatRoomPreview {
		timestamp: None,
		badge: None,
		last_message: None,
		last_reaction: None,
		unseen_reactions: 0,
		pinned: true,
		activity: None,
	};
	let preview = HostChatSetRoomPreviewRequest { room_id: "daily".to_owned(), preview };
	assert_eq!(
		chat.set_chat_room_preview(&product, preview).await,
		Ok(ChatRoomChangeOutcome::Applied),
		"a method with a default answer reaches the store, not the default"
	);
	let update = ChatFeedUpdate::New(ChatMessage {
		message_id: "welcome".to_owned(),
		origin: ChatMessageOrigin { participant_id: "product".to_owned() },
		timestamp: 1,
		body: ChatMessageBody::Text { text: "welcome".to_owned() },
		status: ChatMessageStatus::Sent,
		reply: None,
		edited_at: None,
		reactions: Vec::new(),
		request: false,
	});
	let update = HostChatUpdateFeedRequest { room_id: "daily".to_owned(), update };
	assert_eq!(chat.update_chat_feed(&product, update, true).await, Ok(ChatFeedOutcome::Applied));
	let delete = HostChatDeleteRoomRequest { room_id: "daily".to_owned() };
	assert_eq!(chat.delete_chat_room(&product, delete).await, Ok(ChatRoomChangeOutcome::Applied));

	let recorded: Vec<_> = lines(&transcript)
		.into_iter()
		.map(|line| (line["kind"].clone(), line["productId"].clone(), line["messageId"].clone()))
		.collect();
	let line =
		|kind: &str, message_id: Value| (Value::from(kind), Value::from("chat.dot"), message_id);
	assert_eq!(
		recorded,
		[
			line("room", Value::Null),
			line("message", Value::from(posted.message_id)),
			line("footer", Value::Null),
			line("preview", Value::Null),
			line("feed", Value::from("welcome")),
			line("deleteRoom", Value::Null),
		]
	);
}
