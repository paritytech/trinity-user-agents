//! In-memory Chat host for the CLI.
//!
//! Rooms, bots and messages live for the length of the process: this exists to
//! make a chat product runnable headlessly, not to be a chat backend.
//!
//! [`ChatLog`] records accepted posts, declarations and feed updates when
//! `TRUAPI_CHAT_LOG` names a path. A product-sourced feed has no open screen
//! in a headless host, so it leaves no message history here.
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
	host_logic::chat_rooms::{
		self, ChatFeedDecision, ChatFeedMatches, ChatFeedRoomSnapshot, ChatFeedWrite,
		ChatMessageAuthor, ChatStoredMessage,
	},
	latest::{
		ChatBotRegistrationStatus, ChatFeedUpdate, ChatIconChange, ChatMessageBody,
		ChatMessageStatus, ChatReply, ChatRoom, ChatRoomConfig, ChatRoomFooter, ChatRoomMetadata,
		ChatRoomParticipation, ChatRoomPreview, ChatRoomRegistrationStatus, GenericError,
		HostChatCreateRoomError, HostChatCreateRoomRequest, HostChatDeleteRoomRequest,
		HostChatListSubscribeItem, HostChatPostMessageError, HostChatPostMessageRequest,
		HostChatPostMessageResponse, HostChatRegisterBotError, HostChatRegisterBotRequest,
		HostChatRegisterBotResponse, HostChatSetRoomFooterRequest, HostChatSetRoomMetadataRequest,
		HostChatSetRoomPreviewRequest, HostChatUpdateFeedError, HostChatUpdateFeedRequest,
	},
	platform::{
		ChatFeedOutcome, ChatPlatform, ChatRoomChangeOutcome, ChatRoomState, ProductContext,
		ProductId, chat_room_icon_text,
	},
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

struct Room {
	participating_as: ChatRoomParticipation,
	config: ChatRoomConfig,
	metadata: ChatRoomMetadata,
	footer: ChatRoomFooter,
	preview: Option<ChatRoomPreview>,
	messages: BTreeMap<String, FeedMessage>,
}

struct FeedMessage {
	/// A first-version post has no feed body until edited or replaced.
	body: Option<ChatMessageBody>,
	reply: Option<ChatReply>,
	edited_at: Option<u64>,
	status: ChatMessageStatus,
	reactions: BTreeSet<(String, String)>,
}

impl Room {
	fn new(request: &HostChatCreateRoomRequest) -> Self {
		Self {
			participating_as: ChatRoomParticipation::RoomHost,
			config: request.config.clone(),
			metadata: ChatRoomMetadata {
				name: request.name.clone(),
				description: None,
				icon: request.icon.clone().map_or(ChatIconChange::Remove, ChatIconChange::Set),
				placeholder: None,
			},
			footer: ChatRoomFooter::TextInput,
			preview: None,
			messages: BTreeMap::new(),
		}
	}

	fn matches(&self, room_id: &str, id: &str) -> ChatFeedMatches {
		let stored_id = chat_rooms::chat_stored_message_id(room_id, id);
		let pushed = self
			.messages
			.contains_key(&stored_id)
			.then_some(ChatStoredMessage { stored_id, author: ChatMessageAuthor::Product });
		// Only generated post ids are bare. A message id containing a slash
		// must not address another message by its internal pushed id.
		let bare = (!id.contains('/') && self.messages.contains_key(id)).then(|| {
			ChatStoredMessage { stored_id: id.to_owned(), author: ChatMessageAuthor::Product }
		});
		ChatFeedMatches { pushed, bare }
	}

	fn update(&mut self, request: &HostChatUpdateFeedRequest) -> ChatFeedOutcome {
		let room_id = &request.room_id;
		let prepared = chat_rooms::prepare_chat_feed_update(request.update.clone());
		let read = prepared.read();
		let snapshot = ChatFeedRoomSnapshot {
			chat_key: room_id.clone(),
			persist: !self.config.product_source,
			target: self.matches(room_id, &read.message_id),
			reply_to: read
				.reply_to
				.as_ref()
				.map(|id| self.matches(room_id, id))
				.unwrap_or_default(),
		};
		let decision = chat_rooms::chat_feed_decision(&prepared, Some(&snapshot))
			.expect("the snapshot uses only the ids of this update");
		let write = match decision {
			ChatFeedDecision::Refuse { error } => return ChatFeedOutcome::Refused { error },
			ChatFeedDecision::Apply { write } => write,
		};
		match write {
			ChatFeedWrite::Nothing => {},
			ChatFeedWrite::Insert { stored_id, reply_to } => {
				let ChatFeedUpdate::New(message) = &request.update else {
					unreachable!("only New inserts a message")
				};
				self.messages.insert(
					stored_id,
					FeedMessage {
						body: Some(message.body.clone()),
						reply: reply_to.and(message.reply.clone()),
						edited_at: message.edited_at,
						status: message.status,
						reactions: BTreeSet::new(),
					},
				);
			},
			ChatFeedWrite::Delete { stored_id } => {
				self.messages.remove(&stored_id);
			},
			ChatFeedWrite::Edit { stored_id, edited_at } => {
				let ChatFeedUpdate::Edited { body, .. } = &request.update else {
					unreachable!("only Edited changes the edit mark")
				};
				let message = self.message(&stored_id);
				message.body = Some(body.clone());
				message.edited_at = Some(edited_at);
			},
			ChatFeedWrite::Replace { stored_id, reply_to } => {
				let ChatFeedUpdate::Replaced(replacement) = &request.update else {
					unreachable!("only Replaced changes the body and reply")
				};
				let message = self.message(&stored_id);
				message.body = Some(replacement.body.clone());
				message.reply = reply_to.and(replacement.reply.clone());
			},
			ChatFeedWrite::PlaceReaction { stored_id, participant_id, emoji } => {
				self.message(&stored_id).reactions.insert((participant_id, emoji));
			},
			ChatFeedWrite::RemoveReaction { stored_id, participant_id, emoji } => {
				self.message(&stored_id).reactions.remove(&(participant_id, emoji));
			},
			ChatFeedWrite::SetStatus { stored_id, status } => {
				self.message(&stored_id).status = status;
			},
		}
		ChatFeedOutcome::Applied
	}

	fn message(&mut self, stored_id: &str) -> &mut FeedMessage {
		self.messages.get_mut(stored_id).expect("the feed decision found this message")
	}
}

/// Rooms, bots and posted messages for one process.
#[derive(Default)]
struct State {
	/// How this host takes part in each room, under the product and the room
	/// id.
	rooms: BTreeMap<RoomKey, Room>,
	/// Registered bots, under the product and the bot id. A bot is not a
	/// room, so registering one does not republish the room list.
	bots: BTreeSet<(ProductId, String)>,
	/// Last generated message number, skipping ids already used by the feed.
	next_id: usize,
	/// Live room-list subscribers, one per product connection. Each gets the
	/// list of its product.
	subscribers: Vec<Subscriber>,
}

impl State {
	fn hosted(
		&mut self,
		product: &ProductContext,
		room_id: &str,
	) -> Result<&mut Room, GenericError> {
		self.rooms
			.get_mut(&RoomKey::new(&product.product_id, room_id))
			.filter(|room| room.participating_as == ChatRoomParticipation::RoomHost)
			.ok_or_else(|| GenericError { reason: format!("unknown hosted room {room_id:?}") })
	}

	/// The room list of `product_id`, in room-id order so a replacement that
	/// changes nothing is byte-identical to the one before it.
	fn room_list(&self, product_id: &ProductId) -> HostChatListSubscribeItem {
		HostChatListSubscribeItem {
			rooms: self
				.rooms
				.iter()
				.filter(|(key, _)| key.product_id == *product_id)
				.map(|(key, room)| ChatRoom {
					room_id: key.room_id.clone(),
					participating_as: room.participating_as,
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
		self.state.lock().expect("CLI chat state poisoned")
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
		let product_id = &product.product_id;
		let key = RoomKey::new(product_id, &room_id);
		let mut state = self.lock();
		let (status, changed) = match state.rooms.entry(key) {
			Entry::Vacant(entry) => {
				entry.insert(Room::new(&request));
				state.republish(product_id);
				(ChatRoomRegistrationStatus::New, request.config != ChatRoomConfig::default())
			},
			Entry::Occupied(mut entry) => {
				let room = entry.get_mut();
				if room.participating_as == ChatRoomParticipation::Bot {
					return Err(HostChatCreateRoomError::PermissionDenied);
				}
				if room.config.product_source != request.config.product_source {
					room.messages.clear();
					room.preview = None;
				}
				let changed = room.config != request.config;
				room.config = request.config.clone();
				(ChatRoomRegistrationStatus::Exists, changed)
			},
		};
		drop(state);
		let icon = chat_room_icon_text(request.icon.as_ref());
		self.log.registration(product_id, "room", &room_id, &request.name, &icon);
		if changed {
			self.log.declaration(product_id, "config", &room_id, &request.config);
		}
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
		let mut next_id = state.next_id;
		let room = state
			.hosted(product, &request.room_id)
			.map_err(|error| HostChatPostMessageError::Unknown { reason: error.reason })?;
		if room.config.product_source {
			return Err(HostChatPostMessageError::Unknown {
				reason: "a product-sourced room takes feed updates, not posts".into(),
			});
		}
		let message_id = loop {
			next_id += 1;
			let id = format!("m{next_id}");
			if room.matches(&request.room_id, &id) == ChatFeedMatches::default() {
				break id;
			}
		};
		room.messages.insert(
			message_id.clone(),
			FeedMessage {
				body: None,
				reply: None,
				edited_at: None,
				status: ChatMessageStatus::Sent,
				reactions: BTreeSet::new(),
			},
		);
		state.next_id = next_id;
		drop(state);
		self.log.product_message(product_id, &message_id, &request);
		Ok(HostChatPostMessageResponse { message_id })
	}

	async fn set_chat_room_footer(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomFooterRequest,
	) -> Result<(), GenericError> {
		self.lock().hosted(product, &request.room_id)?.footer = request.footer.clone();
		self.log.declaration(&product.product_id, "footer", &request.room_id, &request);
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
			Some(room) if room.participating_as == ChatRoomParticipation::Bot => ChatRoomState::Bot,
			Some(room) => ChatRoomState::Hosted { config: room.config.clone() },
		})
	}

	async fn set_chat_room_metadata(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomMetadataRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		let mut state = self.lock();
		let room = state.hosted(product, &request.room_id)?;
		let mut metadata = request.metadata.clone();
		if metadata.icon == ChatIconChange::Keep {
			metadata.icon = room.metadata.icon.clone();
		}
		room.metadata = metadata;
		drop(state);
		self.log
			.declaration(&product.product_id, "metadata", &request.room_id, &request);
		Ok(ChatRoomChangeOutcome::Applied)
	}

	async fn set_chat_room_preview(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomPreviewRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		let mut state = self.lock();
		let room = state.hosted(product, &request.room_id)?;
		if !room.config.product_source && request.preview.shows_the_user() {
			return Err(GenericError { reason: "the host owns the user's preview".into() });
		}
		room.preview = Some(request.preview.clone());
		drop(state);
		self.log.declaration(&product.product_id, "preview", &request.room_id, &request);
		Ok(ChatRoomChangeOutcome::Applied)
	}

	async fn delete_chat_room(
		&self,
		product: &ProductContext,
		request: HostChatDeleteRoomRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		let key = RoomKey::new(&product.product_id, &request.room_id);
		let mut state = self.lock();
		if let Entry::Occupied(entry) = state.rooms.entry(key) &&
			entry.get().participating_as == ChatRoomParticipation::RoomHost
		{
			entry.remove();
			state.republish(&product.product_id);
		}
		drop(state);
		self.log
			.declaration(&product.product_id, "deleteRoom", &request.room_id, &request);
		Ok(ChatRoomChangeOutcome::Applied)
	}

	async fn update_chat_feed(
		&self,
		product: &ProductContext,
		request: HostChatUpdateFeedRequest,
		_persist: bool,
	) -> Result<ChatFeedOutcome, GenericError> {
		let key = RoomKey::new(&product.product_id, &request.room_id);
		let mut state = self.lock();
		let Some(room) = state.rooms.get_mut(&key) else {
			return Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::UnknownRoom });
		};
		if room.participating_as == ChatRoomParticipation::Bot {
			return Ok(ChatFeedOutcome::Refused { error: HostChatUpdateFeedError::NotRoomHost });
		}
		let persist = !room.config.product_source;
		let outcome = room.update(&request);
		drop(state);
		if outcome == ChatFeedOutcome::Applied {
			self.log.feed(&product.product_id, &request, persist);
		}
		Ok(outcome)
	}
}

#[cfg(test)]
mod tests;
