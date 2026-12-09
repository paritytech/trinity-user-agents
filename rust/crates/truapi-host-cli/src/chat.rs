//! In-memory Chat host for the CLI.
//!
//! Rooms, bots and messages live for the length of the process: this exists to
//! make a chat product runnable headlessly, not to be a chat backend.
//!
//! Every message the core hands over is appended to the transcript named by
//! `TRUAPI_CHAT_LOG`, one JSON object per line. A product-visible error alone
//! cannot tell "the core rejected this before any host saw it" apart from "the
//! host was handed it and refused", and that distinction is the whole point of
//! screening content in the runtime; the transcript is what lets a battery
//! assert the first reading.

use std::{
	collections::{BTreeMap, BTreeSet},
	sync::{Arc, Mutex},
};

use futures::{
	StreamExt,
	channel::mpsc,
	stream::{self, BoxStream},
};
use parity_scale_codec::Encode;
use truapi::{
	latest::{
		ChatBotRegistrationStatus, ChatRoomConfig, ChatRoomRegistrationStatus, GenericError,
		HostChatCreateRoomError, HostChatCreateRoomRequest, HostChatListSubscribeItem,
		HostChatPostMessageError, HostChatPostMessageRequest, HostChatPostMessageResponse,
		HostChatRegisterBotError, HostChatRegisterBotRequest, HostChatRegisterBotResponse,
		HostChatSetRoomFooterRequest,
	},
	platform::{ChatPlatform, ChatRoomState, ProductContext, chat_room_icon_text},
	v01::{ChatRoom, ChatRoomParticipation},
};

use crate::transcript::Transcript;

/// Rooms, bots and posted messages for one process.
#[derive(Default)]
struct State {
	/// Room id to how this host participates in it.
	rooms: BTreeMap<String, ChatRoomParticipation>,
	/// Registered bot ids. A bot is not a room, so registering one does not
	/// republish the room list.
	bots: BTreeSet<String>,
	/// Messages accepted so far. The count is what the next message id counts
	/// from, and a product correlates an action trigger against that id.
	accepted: usize,
	/// Live room-list subscribers, one per product connection.
	subscribers: Vec<mpsc::UnboundedSender<HostChatListSubscribeItem>>,
}

/// A chat host that keeps everything in memory.
pub struct CliChatHost {
	state: Mutex<State>,
	transcript: Transcript,
}

impl CliChatHost {
	/// Build a chat host, writing a transcript when `TRUAPI_CHAT_LOG` names a
	/// path.
	pub fn from_env() -> Arc<Self> {
		Self::new(Transcript::from_env("TRUAPI_CHAT_LOG", "chat"))
	}

	/// Build a chat host recording to `transcript`.
	fn new(transcript: Transcript) -> Arc<Self> {
		Arc::new(Self { state: Mutex::new(State::default()), transcript })
	}

	fn lock(&self) -> std::sync::MutexGuard<'_, State> {
		self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
	}

	/// Current room list, in room-id order so a replacement that changes
	/// nothing is byte-identical to the one before it.
	fn room_list(state: &State) -> HostChatListSubscribeItem {
		HostChatListSubscribeItem {
			rooms: state
				.rooms
				.iter()
				.map(|(room_id, participating_as)| ChatRoom {
					room_id: room_id.clone(),
					participating_as: *participating_as,
				})
				.collect(),
		}
	}

	/// Send the current list to every live subscriber, dropping closed ones.
	fn republish(state: &mut State) {
		let item = Self::room_list(state);
		state
			.subscribers
			.retain(|subscriber| subscriber.unbounded_send(item.clone()).is_ok());
	}

	/// Append one accepted message to the transcript, if one is configured.
	fn record_message(&self, message_id: &str, request: &HostChatPostMessageRequest) {
		self.transcript.record(serde_json::json!({
			"kind": "message",
			"messageId": message_id,
			"roomId": request.room_id,
			"variant": <&str>::from(&request.payload),
			// The payload as the host received it. A summary would let a
			// difference between what a product sent and what a host stored
			// hide behind the summary.
			"payload": hex::encode(request.payload.encode()),
			"alt": request.alt,
		}));
	}

	/// Append one accepted room or bot registration.
	fn record_registration(&self, kind: &str, id: &str, name: &str, icon: &str) {
		self.transcript.record(serde_json::json!({
			"kind": kind,
			"id": id,
			"name": name,
			// Icons resolve before a host sees them, so record what arrived
			// rather than what the product typed.
			"icon": icon,
		}));
	}
}

#[async_trait::async_trait]
impl ChatPlatform for CliChatHost {
	async fn create_chat_room(
		&self,
		_product: &ProductContext,
		room_id: String,
		request: HostChatCreateRoomRequest,
	) -> Result<ChatRoomRegistrationStatus, HostChatCreateRoomError> {
		// This host stores the messages of every room and serves no part of a
		// room for the product, so it keeps only the default configuration. It
		// refuses another one before it creates anything.
		if request.config != ChatRoomConfig::default() {
			return Err(HostChatCreateRoomError::Unknown {
				reason: "this host keeps only the default room configuration".to_string(),
			});
		}
		let mut state = self.lock();
		let status = if state.rooms.contains_key(&room_id) {
			ChatRoomRegistrationStatus::Exists
		} else {
			state.rooms.insert(room_id.clone(), ChatRoomParticipation::RoomHost);
			Self::republish(&mut state);
			ChatRoomRegistrationStatus::New
		};
		drop(state);
		let icon = chat_room_icon_text(request.icon.as_ref());
		self.record_registration("room", &room_id, &request.name, &icon);
		Ok(status)
	}

	async fn register_chat_bot(
		&self,
		_product: &ProductContext,
		request: HostChatRegisterBotRequest,
	) -> Result<HostChatRegisterBotResponse, HostChatRegisterBotError> {
		let mut state = self.lock();
		let status = if state.bots.insert(request.bot_id.clone()) {
			ChatBotRegistrationStatus::New
		} else {
			ChatBotRegistrationStatus::Exists
		};
		drop(state);
		self.record_registration("bot", &request.bot_id, &request.name, &request.icon);
		Ok(HostChatRegisterBotResponse { status })
	}

	async fn post_chat_message(
		&self,
		_product: &ProductContext,
		request: HostChatPostMessageRequest,
	) -> Result<HostChatPostMessageResponse, HostChatPostMessageError> {
		let mut state = self.lock();
		if !state.rooms.contains_key(&request.room_id) {
			// A room this host never created is not one it can store against.
			return Err(HostChatPostMessageError::Unknown {
				reason: format!("unknown room {:?}", request.room_id),
			});
		}
		state.accepted += 1;
		let message_id = format!("m{}", state.accepted);
		drop(state);
		self.record_message(&message_id, &request);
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
		_product: &ProductContext,
	) -> BoxStream<'static, Result<HostChatListSubscribeItem, GenericError>> {
		let mut state = self.lock();
		let snapshot = Self::room_list(&state);
		let (sender, receiver) = mpsc::unbounded();
		state.subscribers.push(sender);
		// The snapshot first, then every replacement, so a product that
		// subscribes before creating a room still sees the room it creates.
		stream::once(async move { Ok(snapshot) }).chain(receiver.map(Ok)).boxed()
	}

	async fn chat_room(
		&self,
		_product: &ProductContext,
		room_id: String,
	) -> Result<ChatRoomState, GenericError> {
		Ok(match self.lock().rooms.get(&room_id) {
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
