use std::sync::Mutex;

use futures::{channel::oneshot, executor::block_on};
use truapi::latest::{ChatMessageBody, ChatMessageStatus, ChatRoomConfig, ChatUserAction};

use super::*;
use crate::{
	chat_store::{NativeChatSendRoute, UserActionRegistration},
	host_logic::session::SessionState,
	platform::{ChatPlatform, ProductContext},
	test_support::wait_until,
	time::ManualTimer,
};

const ROOM: &str = "lobby";

/// A Worker connection that records each action and answers when the test
/// says.
#[derive(Clone, Default)]
struct ScriptedWorker {
	sent: Arc<Mutex<Vec<latest::ProductChatUserActionRequest>>>,
	answers: Arc<Mutex<Vec<oneshot::Sender<Answer>>>>,
}

type Answer =
	Result<latest::ProductChatUserActionResponse, CallError<latest::ProductChatUserActionError>>;

struct Fixture {
	_dir: tempfile::TempDir,
	store: Arc<SqliteChatStore>,
	actions: Arc<ChatUserActions>,
	session: Arc<SessionState>,
	timer: Arc<ManualTimer>,
	ctx: ProductContext,
}

mod dispatch;
mod fixtures;

use fixtures::{fixture, register_in};
