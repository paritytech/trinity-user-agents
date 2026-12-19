//! A room whose product keeps its messages: nothing of it reaches the
//! database, its open screen shows what the product gives, and the user's
//! actions go to the product only while the room keeps its messages there.

mod outbox;
mod ownership;
mod recovery;
mod worker;

use std::{
	sync::atomic::{AtomicBool, Ordering},
	task::Poll,
};

use futures::{
	channel::oneshot,
	future::{self, BoxFuture},
};
use truapi::{
	CallError,
	latest::{
		ChatPageAnchor, ChatReactionDetail, ChatReplyPreview, ChatUserAction, HostPlatform,
		ProductChatMessagesQueryRequest, ProductChatMessagesQueryResponse, ProductChatQueryError,
		ProductChatReactionsQueryRequest, ProductChatReactionsQueryResponse,
		ProductChatUserActionError, ProductChatUserActionRequest, ProductChatUserActionResponse,
	},
};

use super::*;
use crate::{
	WorkerState,
	chat_store::product_rooms::{
		ProductRoomEvent, WindowCacheEntry, WindowLimits, open_product_room,
	},
	host_logic::chat_rooms::{ChatOutboxFailure, ChatOutboxStatus, ChatOutboxStep},
	platform::HostInfo,
	runtime::{ChatUserActionLink, ChatUserActions, RuntimeServices, WorkerHold},
	test_support::{self, wait_until},
	time::ManualTimer,
};

const PRODUCT_SOURCE: ChatRoomConfig =
	ChatRoomConfig { product_source: true, reaction_details: false };

/// A product that answers each page and each action as the test scripted.
#[derive(Default)]
struct ScriptedProduct {
	pages: Mutex<Vec<ProductRoomPageAnswer>>,
	pending_page: Mutex<Option<oneshot::Receiver<ProductRoomPageAnswer>>>,
	pending_action: Mutex<Option<oneshot::Receiver<ProductRoomActionAnswer>>>,
	answers: Mutex<Vec<ProductRoomActionAnswer>>,
	asked: Mutex<Vec<ProductChatMessagesQueryRequest>>,
	acted: Mutex<Vec<(u32, ChatUserAction)>>,
}

/// What the screen of a room was shown.
#[derive(Default)]
struct Screen {
	windows: Mutex<Vec<NativeProductRoomWindow>>,
	closed: AtomicBool,
}

/// A Worker that takes every action and gives an empty page.
#[derive(Default)]
struct AnsweringWorker {
	sent: Mutex<Vec<ProductChatUserActionRequest>>,
	pages: Mutex<Vec<ProductChatMessagesQueryRequest>>,
	pending_action: Mutex<Option<oneshot::Receiver<ProductRoomActionAnswer>>>,
	pending_page: Mutex<Option<oneshot::Receiver<ProductRoomPageAnswer>>>,
}

mod fixtures;
mod routing;
mod window;

use self::fixtures::{
	contact, finish, kept_room, key, open, page, room_services, shown_outbox,
	wait_for_page_and_action,
};
