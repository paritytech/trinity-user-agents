//! In-memory Chat host for the CLI.
//!
//! Rooms, bots and messages live for the length of the process: this exists to
//! make a chat product runnable headlessly, not to be a chat backend.
//!
//! Every message and registration it accepts is appended to the [`ChatLog`]
//! that `TRUAPI_CHAT_LOG` names. It stores every message for a room it has,
//! so a message missing from the log is one the core rejected before the host
//! saw it.
//!
//! A room id is unique only among the rooms of one product, because a first
//! version product names its rooms itself. So the host keeps each room under
//! its product and its id, and a product lists, reads and changes only its
//! own rooms: a room of another product is an unknown room. Bots are kept the
//! same way.

use std::{
	collections::{BTreeMap, BTreeSet, btree_map::Entry},
	sync::{Arc, Mutex},
};

use futures::{
	StreamExt,
	channel::mpsc,
	stream::{self, BoxStream},
};
use truapi::{
	latest::{
		ChatBotRegistrationStatus, ChatRoomConfig, ChatRoomRegistrationStatus, GenericError,
		HostChatCreateRoomError, HostChatCreateRoomRequest, HostChatListSubscribeItem,
		HostChatPostMessageError, HostChatPostMessageRequest, HostChatPostMessageResponse,
		HostChatRegisterBotError, HostChatRegisterBotRequest, HostChatRegisterBotResponse,
		HostChatSetRoomFooterRequest,
	},
	platform::{ChatPlatform, ChatRoomState, ProductContext, ProductId, chat_room_icon_text},
	v01::{ChatRoom, ChatRoomParticipation},
};

use crate::chat_log::ChatLog;

/// The product that created a room and the id it names the room with.
///
/// The keys of one product compare by room id, so the rooms of a product stay
/// in room-id order.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct RoomKey {
	product_id: ProductId,
	room_id: String,
}

impl RoomKey {
	/// The key of the room `room_id` of `product_id`.
	fn new(product_id: &ProductId, room_id: &str) -> Self {
		Self { product_id: product_id.clone(), room_id: room_id.to_string() }
	}
}

/// A room-list subscriber, which follows the rooms of one product.
struct Subscriber {
	product_id: ProductId,
	sender: mpsc::UnboundedSender<HostChatListSubscribeItem>,
}

/// Rooms, bots and posted messages for one process.
#[derive(Default)]
struct State {
	/// How this host takes part in each room, under the product and the room
	/// id.
	rooms: BTreeMap<RoomKey, ChatRoomParticipation>,
	/// Registered bots, under the product and the bot id. A bot is not a
	/// room, so registering one does not republish the room list.
	bots: BTreeSet<(ProductId, String)>,
	/// Messages accepted so far. The count is what the next message id counts
	/// from, and a product correlates an action trigger against that id.
	accepted: usize,
	/// Live room-list subscribers, one per product connection. Each gets the
	/// list of its product.
	subscribers: Vec<Subscriber>,
}

impl State {
	/// The room list of `product_id`, in room-id order so a replacement that
	/// changes nothing is byte-identical to the one before it.
	fn room_list(&self, product_id: &ProductId) -> HostChatListSubscribeItem {
		HostChatListSubscribeItem {
			rooms: self
				.rooms
				.iter()
				.filter(|(key, _)| key.product_id == *product_id)
				.map(|(key, participating_as)| ChatRoom {
					room_id: key.room_id.clone(),
					participating_as: *participating_as,
				})
				.collect(),
		}
	}

	/// Send the list of `product_id` to each of its live subscribers. A
	/// subscriber of another product is sent nothing. Every closed subscriber
	/// is dropped, so a run that selects one product after another does not
	/// keep the subscribers of the earlier ones.
	fn republish(&mut self, product_id: &ProductId) {
		let item = self.room_list(product_id);
		self.subscribers.retain(|subscriber| {
			if subscriber.product_id == *product_id {
				subscriber.sender.unbounded_send(item.clone()).is_ok()
			} else {
				!subscriber.sender.is_closed()
			}
		});
	}
}

/// A chat host that keeps everything in memory.
pub struct CliChatHost {
	state: Mutex<State>,
	log: ChatLog,
}

impl CliChatHost {
	/// Build a chat host, writing a transcript when `TRUAPI_CHAT_LOG` names a
	/// path.
	pub fn from_env() -> Arc<Self> {
		Self::new(ChatLog::from_env())
	}

	/// Build a chat host recording to `log`.
	fn new(log: ChatLog) -> Arc<Self> {
		Arc::new(Self { state: Mutex::new(State::default()), log })
	}

	fn lock(&self) -> std::sync::MutexGuard<'_, State> {
		self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
	}
}

#[async_trait::async_trait]
impl ChatPlatform for CliChatHost {
	async fn create_chat_room(
		&self,
		product: &ProductContext,
		room_id: String,
		request: HostChatCreateRoomRequest,
	) -> Result<ChatRoomRegistrationStatus, HostChatCreateRoomError> {
		// This host stores the messages of every room and serves no part of a
		// room for the product, so it keeps only the default configuration. It
		// refuses another one before it creates anything.
		if request.config != ChatRoomConfig::default() {
			return Err(HostChatCreateRoomError::UnsupportedConfig);
		}
		let product_id = &product.product_id;
		let key = RoomKey::new(product_id, &room_id);
		let mut state = self.lock();
		let status = if let Entry::Vacant(entry) = state.rooms.entry(key) {
			entry.insert(ChatRoomParticipation::RoomHost);
			state.republish(product_id);
			ChatRoomRegistrationStatus::New
		} else {
			ChatRoomRegistrationStatus::Exists
		};
		drop(state);
		let icon = chat_room_icon_text(request.icon.as_ref());
		self.log.registration(product_id, "room", &room_id, &request.name, &icon);
		Ok(status)
	}

	async fn register_chat_bot(
		&self,
		product: &ProductContext,
		request: HostChatRegisterBotRequest,
	) -> Result<HostChatRegisterBotResponse, HostChatRegisterBotError> {
		let product_id = &product.product_id;
		let mut state = self.lock();
		let status = if state.bots.insert((product_id.clone(), request.bot_id.clone())) {
			ChatBotRegistrationStatus::New
		} else {
			ChatBotRegistrationStatus::Exists
		};
		drop(state);
		self.log
			.registration(product_id, "bot", &request.bot_id, &request.name, &request.icon);
		Ok(HostChatRegisterBotResponse { status })
	}

	async fn post_chat_message(
		&self,
		product: &ProductContext,
		request: HostChatPostMessageRequest,
	) -> Result<HostChatPostMessageResponse, HostChatPostMessageError> {
		let product_id = &product.product_id;
		let mut state = self.lock();
		if !state.rooms.contains_key(&RoomKey::new(product_id, &request.room_id)) {
			// A room this host never created for the product is not one it
			// can store against.
			return Err(HostChatPostMessageError::Unknown {
				reason: format!("unknown room {:?}", request.room_id),
			});
		}
		state.accepted += 1;
		let message_id = format!("m{}", state.accepted);
		drop(state);
		self.log.product_message(product_id, &message_id, &request);
		Ok(HostChatPostMessageResponse { message_id })
	}

	async fn set_chat_room_footer(
		&self,
		_product: &ProductContext,
		_request: HostChatSetRoomFooterRequest,
	) -> Result<(), GenericError> {
		Ok(())
	}

	fn subscribe_chat_rooms(
		&self,
		product: &ProductContext,
	) -> BoxStream<'static, Result<HostChatListSubscribeItem, GenericError>> {
		let product_id = product.product_id.clone();
		let mut state = self.lock();
		let snapshot = state.room_list(&product_id);
		let (sender, receiver) = mpsc::unbounded();
		state.subscribers.push(Subscriber { product_id, sender });
		// The snapshot first, then every replacement, so a product that
		// subscribes before creating a room still sees the room it creates.
		stream::once(async move { Ok(snapshot) }).chain(receiver.map(Ok)).boxed()
	}

	async fn chat_room(
		&self,
		product: &ProductContext,
		room_id: String,
	) -> Result<ChatRoomState, GenericError> {
		let key = RoomKey::new(&product.product_id, &room_id);
		Ok(match self.lock().rooms.get(&key) {
			None => ChatRoomState::Unknown,
			Some(ChatRoomParticipation::Bot) => ChatRoomState::Bot,
			// `create_chat_room` refuses every configuration but the default,
			// so each room this host keeps has it.
			Some(ChatRoomParticipation::RoomHost) => {
				ChatRoomState::Hosted { config: ChatRoomConfig::default() }
			},
		})
	}
}

#[cfg(test)]
mod tests;
