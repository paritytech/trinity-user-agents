//! Product room declarations, subscriptions and product writes.

use futures::stream::{BoxStream, StreamExt};
use parity_scale_codec::Encode;
use rusqlite::{Connection, params};
use truapi::latest::{
	ChatBotRegistrationStatus, ChatIconChange, ChatMessageBody, ChatMessageContent,
	ChatMessageStatus, ChatRoom, ChatRoomBadge, ChatRoomFooter, ChatRoomParticipation,
	ChatRoomPreview, ChatRoomRegistrationStatus, GenericError, HostChatCreateRoomError,
	HostChatCreateRoomRequest, HostChatDeleteRoomRequest, HostChatListSubscribeItem,
	HostChatPostMessageError, HostChatPostMessageRequest, HostChatPostMessageResponse,
	HostChatRegisterBotError, HostChatRegisterBotRequest, HostChatRegisterBotResponse,
	HostChatSetRoomFooterRequest, HostChatSetRoomMetadataRequest, HostChatSetRoomPreviewRequest,
	HostChatUpdateFeedRequest,
};

use super::{
	ChatStoreError, ProductRoomEvent, ProductRoomKey, SqliteChatStore, dao, database, error,
	import, outbox,
};
use crate::{
	ProductId,
	host_logic::chat_rooms::{self, ChatMessageAuthor, ChatRoomConfigDecision},
	platform::{
		ChatFeedOutcome, ChatPlatform, ChatRoomChangeOutcome, ChatRoomState, ProductContext,
	},
	unix_time,
};

impl SqliteChatStore {
	/// Insert a host-placed room if it is absent. Answers whether it inserted
	/// the room; a product's later `create_room` finds it and upgrades it.
	/// Current room subscribers are notified after an actual insertion.
	pub async fn place_room(
		&self,
		product_id: &ProductId,
		room_id: &str,
		name: &str,
	) -> Result<bool, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		let name = name.to_owned();
		self.write(move |conn| {
			if import::legacy_room_blocked(conn, &product, &room_id)? ||
				dao::load_room(conn, &product, &room_id)?.is_some()
			{
				return Ok(false);
			}
			let now = dao::to_i64(unix_time::current_unix_millis());
			let chat_key = dao::product_chat_key(&product, &room_id);
			let inserted = conn.execute(
				r#"INSERT INTO chat_rooms (
				       product_id, room_id, chat_key, name, icon, description, placeholder,
				       footer, config, config_generation, preview, badge_kind, badge_count,
				       created_at, updated_at
				   )
				   VALUES (?1, ?2, ?3, ?4, NULL, NULL, NULL, NULL, NULL, 0, NULL, 0, 0, ?5, ?5)
				   ON CONFLICT(product_id, room_id) DO NOTHING"#,
				params![product.as_str(), room_id, chat_key, name, now],
			)?;
			if inserted > 0 {
				database::bump_revision(conn)?;
			}
			Ok(inserted > 0)
		})
		.await
	}

	/// A successful declaration or deletion ends the old registration before
	/// another write, registration or dispatch can use the room. `write`
	/// answers the event that tells the open screens what it committed.
	async fn write_room_declaration<T: Send + 'static>(
		&self,
		product: ProductId,
		room_id: String,
		write: impl FnOnce(&Connection) -> Result<(T, ProductRoomEvent), ChatStoreError>
		+ Send
		+ 'static,
	) -> Result<T, ChatStoreError> {
		let order = self.user_action_order.lock_arc().await;
		let store = self.clone();
		database::complete_write(async move {
			let _order = order;
			let (value, event) = store.write(write).await?;
			let key = ProductRoomKey { product_id: product, room_id };
			let (hub, declaration) = {
				let mut routes = store.lock_routes();
				if let Some(owner) = routes.owner.as_mut() &&
					let Some(rooms) = owner.rooms.get_mut(&key.product_id)
				{
					rooms.remove(&key.room_id);
					if rooms.is_empty() {
						owner.rooms.remove(&key.product_id);
					}
				}
				let declaration =
					routes.declarations.remove(&key).and_then(|entry| entry.upgrade());
				(routes.product_rooms.hub(), declaration)
			};
			if let Some(declaration) = declaration {
				declaration.cancel();
			}
			event.end_declaration(&hub, &key);
			Ok(value)
		})
		.await
	}

	/// Delete a product room and its history. Answers whether it existed.
	pub async fn delete_room(
		&self,
		product_id: &ProductId,
		room_id: &str,
	) -> Result<bool, ChatStoreError> {
		let product = product_id.clone();
		let room_id = room_id.to_owned();
		self.write_room_declaration(product.clone(), room_id.clone(), move |conn| {
			let deleted = conn.execute(
				r#"DELETE FROM chat_rooms
				   WHERE product_id = ?1 AND room_id = ?2"#,
				params![product.as_str(), room_id],
			)?;
			if deleted > 0 {
				database::bump_revision(conn)?;
			}
			Ok((deleted > 0, ProductRoomEvent::Deleted))
		})
		.await
	}
}

#[async_trait::async_trait]
impl ChatPlatform for SqliteChatStore {
	async fn create_chat_room(
		&self,
		product: &ProductContext,
		room_id: String,
		request: HostChatCreateRoomRequest,
	) -> Result<ChatRoomRegistrationStatus, HostChatCreateRoomError> {
		let product_id = product.product_id.clone();
		let HostChatCreateRoomRequest { name, icon, config, .. } = request;
		let support = self.room_support;
		let store = self.clone();
		let result = self
			.write_room_declaration(product_id.clone(), room_id.clone(), move |conn| {
				if import::legacy_room_blocked(conn, &product_id, &room_id)? {
					return Err(ChatStoreError::InvalidData {
						reason: format!(
							"room {room_id} stays in legacy native storage and cannot be created in the chat store"
						),
					});
				}
				let now = dao::to_i64(unix_time::current_unix_millis());
				let icon_bytes = icon.as_ref().map(Encode::encode);
				let existing = dao::load_room(conn, &product_id, &room_id)?;
				let stored_config = existing.as_ref().and_then(|room| room.config.clone());
				let decision =
					chat_rooms::chat_room_config_decision(stored_config, config, support);
				let status = if let Some(existing) = existing {
					let (config_bytes, config_generation, discard_history) = match decision {
						ChatRoomConfigDecision::Unsupported => {
							return Err(ChatStoreError::UnsupportedConfig);
						},
						ChatRoomConfigDecision::Unchanged => {
							(existing.config.clone(), existing.config_generation, false)
						},
						ChatRoomConfigDecision::Store { config, discard_history } => {
							(Some(config), existing.config_generation + 1, discard_history)
						},
					};
					// Each declaration ends the room's registration for user
					// actions: a product registers again after it.
					let changed = existing.name != name ||
						existing.icon != icon_bytes ||
						existing.config != config_bytes ||
						existing.config_generation != config_generation ||
						existing.user_actions_owner != 0 ||
						discard_history;
					if changed {
						if discard_history {
							conn.execute(
								r#"DELETE FROM chat_messages
								   WHERE chat_key = ?1"#,
								params![existing.chat_key],
							)?;
						}
						let preview = if discard_history { None } else { existing.preview };
						let (badge_kind, badge_count) = if discard_history {
							(0, 0)
						} else {
							(existing.badge_kind, existing.badge_count)
						};
						conn.execute(
							r#"UPDATE chat_rooms
							   SET name = ?1, icon = ?2, config = ?3, config_generation = ?4,
							       preview = ?5, badge_kind = ?6, badge_count = ?7,
							       updated_at = ?8, user_actions = 0
							   WHERE product_id = ?9 AND room_id = ?10"#,
							params![
								name,
								icon_bytes,
								config_bytes,
								dao::to_i64(u64::from(config_generation)),
								preview,
								badge_kind,
								badge_count,
								now,
								product_id.as_str(),
								room_id,
							],
						)?;
						if config_generation != existing.config_generation {
							let room = dao::load_room(conn, &product_id, &room_id)?
								.ok_or(ChatStoreError::UnknownRoom)?;
							outbox::retire_generation(&store, conn, &room)?;
						}
						database::bump_revision(conn)?;
					}
					ChatRoomRegistrationStatus::Exists
				} else {
					let (config_bytes, config_generation): (Option<Vec<u8>>, u32) = match decision {
						ChatRoomConfigDecision::Unsupported => {
							return Err(ChatStoreError::UnsupportedConfig);
						},
						ChatRoomConfigDecision::Unchanged => (None, 0),
						ChatRoomConfigDecision::Store { config, .. } => (Some(config), 1),
					};
					let chat_key = dao::product_chat_key(&product_id, &room_id);
					conn.execute(
						r#"INSERT INTO chat_rooms (
						       product_id, room_id, chat_key, name, icon, description, placeholder,
						       footer, config, config_generation, preview, badge_kind, badge_count,
						       created_at, updated_at
						   )
						   VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, NULL, ?6, ?7, NULL, 0, 0, ?8, ?8)"#,
						params![
							product_id.as_str(),
							room_id,
							chat_key,
							name,
							icon_bytes,
							config_bytes,
							dao::to_i64(u64::from(config_generation)),
							now,
						],
					)?;
					database::bump_revision(conn)?;
					ChatRoomRegistrationStatus::New
				};
				let product_source = dao::load_room(conn, &product_id, &room_id)?
					.is_some_and(|room| dao::room_config(&room).product_source);
				let event = if product_source {
					ProductRoomEvent::Reset
				} else {
					ProductRoomEvent::HostStored
				};
				Ok((status, event))
			})
			.await;
		match result {
			Ok(status) => Ok(status),
			Err(ChatStoreError::UnsupportedConfig) => {
				Err(HostChatCreateRoomError::UnsupportedConfig)
			},
			Err(error) => Err(HostChatCreateRoomError::Unknown { reason: error.to_string() }),
		}
	}

	async fn register_chat_bot(
		&self,
		product: &ProductContext,
		request: HostChatRegisterBotRequest,
	) -> Result<HostChatRegisterBotResponse, HostChatRegisterBotError> {
		let product_id = product.product_id.clone();
		let result = self
			.write(move |conn| {
				let now = dao::to_i64(unix_time::current_unix_millis());
				let inserted = conn.execute(
					r#"INSERT INTO chat_bots (product_id, bot_id, name, icon, created_at)
					   VALUES (?1, ?2, ?3, ?4, ?5)
					   ON CONFLICT(product_id, bot_id) DO NOTHING"#,
					params![product_id.as_str(), request.bot_id, request.name, request.icon, now],
				)?;
				if inserted > 0 {
					database::bump_revision(conn)?;
					Ok(ChatBotRegistrationStatus::New)
				} else {
					Ok(ChatBotRegistrationStatus::Exists)
				}
			})
			.await;
		result
			.map(|status| HostChatRegisterBotResponse { status })
			.map_err(|error| HostChatRegisterBotError::Unknown { reason: error.to_string() })
	}

	async fn post_chat_message(
		&self,
		product: &ProductContext,
		request: HostChatPostMessageRequest,
	) -> Result<HostChatPostMessageResponse, HostChatPostMessageError> {
		let body = post_message_body(request.payload, request.alt)
			.map_err(|error| HostChatPostMessageError::Unknown { reason: error.to_string() })?;
		let product_id = product.product_id.clone();
		let room_id = request.room_id;
		let result = self
			.write(move |conn| {
				let room = dao::host_stored_room(conn, &product_id, &room_id)?;
				let stored_id = dao::new_message_id();
				let (body_bytes, body_kind, searchable) = dao::encode_body_parts(&body);
				let order = dao::next_order(conn)?;
				let now = dao::to_i64(unix_time::current_unix_millis());
				conn.execute(
					r#"INSERT INTO chat_messages (
					       stored_id, chat_key, room_id, author, origin_participant_id, timestamp,
					       body, body_kind, searchable_content, status, reply_to, edited_at,
					       request, unread, order_seq, revision_body, revision_edited_at
					   )
					   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, NULL, 0, 1, ?11, NULL, NULL)"#,
					params![
						stored_id,
						room.chat_key,
						room.room_id,
						dao::author_code(ChatMessageAuthor::Product),
						"product",
						now,
						body_bytes,
						body_kind,
						searchable,
						dao::status_code(ChatMessageStatus::Sent),
						order,
					],
				)?;
				database::bump_revision(conn)?;
				Ok(stored_id)
			})
			.await;
		result
			.map(|message_id| HostChatPostMessageResponse { message_id })
			.map_err(|error| HostChatPostMessageError::Unknown { reason: error.to_string() })
	}

	async fn set_chat_room_footer(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomFooterRequest,
	) -> Result<(), GenericError> {
		let product_id = product.product_id.clone();
		let footer = match request.footer {
			ChatRoomFooter::TextInput => None,
			footer => Some(footer.encode()),
		};
		self.write(move |conn| {
			let room = dao::load_room(conn, &product_id, &request.room_id)?
				.ok_or(ChatStoreError::UnknownRoom)?;
			if room.footer != footer {
				conn.execute(
					r#"UPDATE chat_rooms
					   SET footer = ?1, updated_at = ?2
					   WHERE product_id = ?3 AND room_id = ?4"#,
					params![
						footer,
						dao::to_i64(unix_time::current_unix_millis()),
						product_id.as_str(),
						request.room_id,
					],
				)?;
				database::bump_revision(conn)?;
			}
			Ok(())
		})
		.await
		.map_err(error::store_error)
	}

	fn subscribe_chat_rooms(
		&self,
		product: &ProductContext,
	) -> BoxStream<'static, Result<HostChatListSubscribeItem, GenericError>> {
		const PRODUCT_ROOMS: &str = r#"
			SELECT room_id
			FROM chat_rooms
			WHERE product_id = ?1
			ORDER BY room_id
		"#;
		let product_id = product.product_id.clone();
		self.shared
			.db
			.observe(PRODUCT_ROOMS, move |statement| {
				statement.query_map([product_id.as_str()], |row| {
					Ok(ChatRoom {
						room_id: row.get(0)?,
						participating_as: ChatRoomParticipation::RoomHost,
					})
				})
			})
			.map(|rooms| {
				rooms
					.map(|rooms| HostChatListSubscribeItem { rooms })
					.map_err(|error| error::store_error(error.into()))
			})
			.boxed()
	}

	async fn chat_room(
		&self,
		product: &ProductContext,
		room_id: String,
	) -> Result<ChatRoomState, GenericError> {
		let product_id = product.product_id.clone();
		self.read(move |conn| {
			Ok(dao::load_room(conn, &product_id, &room_id)?
				.map(|room| ChatRoomState::Hosted { config: dao::room_config(&room) }))
		})
		.await
		.map(|room| room.unwrap_or(ChatRoomState::Unknown))
		.map_err(error::store_error)
	}

	async fn set_chat_room_metadata(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomMetadataRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		let product_id = product.product_id.clone();
		self.write(move |conn| {
			let room = dao::load_room(conn, &product_id, &request.room_id)?
				.ok_or(ChatStoreError::UnknownRoom)?;
			let icon = match &request.metadata.icon {
				ChatIconChange::Keep => room.icon.clone(),
				ChatIconChange::Remove => None,
				ChatIconChange::Set(icon) => Some(icon.encode()),
			};
			let changed = room.name != request.metadata.name ||
				room.description != request.metadata.description ||
				room.placeholder != request.metadata.placeholder ||
				room.icon != icon;
			if changed {
				conn.execute(
					r#"UPDATE chat_rooms
					   SET name = ?1, description = ?2, placeholder = ?3, icon = ?4, updated_at = ?5
					   WHERE product_id = ?6 AND room_id = ?7"#,
					params![
						request.metadata.name,
						request.metadata.description,
						request.metadata.placeholder,
						icon,
						dao::to_i64(unix_time::current_unix_millis()),
						product_id.as_str(),
						request.room_id,
					],
				)?;
				database::bump_revision(conn)?;
			}
			Ok(ChatRoomChangeOutcome::Applied)
		})
		.await
		.map_err(error::store_error)
	}

	async fn set_chat_room_preview(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomPreviewRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		let product_id = product.product_id.clone();
		self.write(move |conn| {
			let room = dao::load_room(conn, &product_id, &request.room_id)?
				.ok_or(ChatStoreError::UnknownRoom)?;
			if !dao::room_config(&room).product_source && request.preview.shows_the_user() {
				return Err(ChatStoreError::HostStoredRoom);
			}
			let (badge_kind, badge_count) = badge_columns(&request.preview);
			let preview = chat_rooms::encode_chat_room_preview(request.preview);
			if room.preview.as_deref() != Some(preview.as_slice()) ||
				room.badge_kind != badge_kind ||
				room.badge_count != badge_count
			{
				conn.execute(
					r#"UPDATE chat_rooms
					   SET preview = ?1, badge_kind = ?2, badge_count = ?3, updated_at = ?4
					   WHERE product_id = ?5 AND room_id = ?6"#,
					params![
						preview,
						badge_kind,
						badge_count,
						dao::to_i64(unix_time::current_unix_millis()),
						product_id.as_str(),
						request.room_id,
					],
				)?;
				database::bump_revision(conn)?;
			}
			Ok(ChatRoomChangeOutcome::Applied)
		})
		.await
		.map_err(error::store_error)
	}

	async fn delete_chat_room(
		&self,
		product: &ProductContext,
		request: HostChatDeleteRoomRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		self.delete_room(&product.product_id, &request.room_id)
			.await
			.map_err(error::store_error)?;
		Ok(ChatRoomChangeOutcome::Applied)
	}

	async fn update_chat_feed(
		&self,
		product: &ProductContext,
		request: HostChatUpdateFeedRequest,
		_persist: bool,
	) -> Result<ChatFeedOutcome, GenericError> {
		self.update_feed_atomic(product, request).await
	}
}

fn badge_columns(preview: &ChatRoomPreview) -> (i64, i64) {
	match &preview.badge {
		None => (0, 0),
		Some(ChatRoomBadge::UnreadCount { count }) => (1, i64::from(*count)),
		Some(ChatRoomBadge::Image { .. }) => (2, 0),
	}
}

#[must_use]
#[derive(Debug, thiserror::Error)]
enum UnsupportedMessage {
	#[error("this host cannot store a rich text message")]
	RichText,
	#[error("this host cannot store an actions message")]
	Actions,
	#[error("this host cannot store a file message")]
	File,
	#[error("this host cannot store a reaction message")]
	Reaction,
	#[error("this host cannot store a reaction removal message")]
	ReactionRemoved,
}

fn post_message_body(
	content: ChatMessageContent,
	alt: Option<String>,
) -> Result<ChatMessageBody, UnsupportedMessage> {
	match content {
		ChatMessageContent::Text { text } => Ok(ChatMessageBody::Text { text }),
		ChatMessageContent::Custom(custom) => Ok(ChatMessageBody::Custom {
			message: truapi::latest::ChatCustomBody {
				message_type: custom.message_type,
				payload: custom.payload,
			},
			alt,
		}),
		ChatMessageContent::RichText(_) => Err(UnsupportedMessage::RichText),
		ChatMessageContent::Actions(_) => Err(UnsupportedMessage::Actions),
		ChatMessageContent::File(_) => Err(UnsupportedMessage::File),
		ChatMessageContent::Reaction(_) => Err(UnsupportedMessage::Reaction),
		ChatMessageContent::ReactionRemoved(_) => Err(UnsupportedMessage::ReactionRemoved),
	}
}
