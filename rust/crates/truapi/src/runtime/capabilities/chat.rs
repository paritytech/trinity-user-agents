//! The chat capability that products call.
//!
//! The core screens each chat call before a host sees it. It normalizes and
//! bounds identifiers and texts. A call that changes a room needs a room that
//! the product hosts. A delete refuses only a room that the product reaches as
//! a bot, because the host deletes a room that does not exist without an error.

use futures::StreamExt;
use tracing::{instrument, warn};
use truapi::{
	CallContext, CallError, Subscription,
	api::Chat,
	latest,
	versioned::{
		chat::{
			HostChatActionSubscribeError, HostChatActionSubscribeItem,
			HostChatActionSubscribeRequest, HostChatCreateRoomError, HostChatCreateRoomRequest,
			HostChatCreateRoomResponse, HostChatDeleteRoomError, HostChatDeleteRoomRequest,
			HostChatDeleteRoomResponse, HostChatListSubscribeError, HostChatListSubscribeItem,
			HostChatListSubscribeRequest, HostChatPostMessageError, HostChatPostMessageRequest,
			HostChatPostMessageResponse, HostChatRegisterBotError, HostChatRegisterBotRequest,
			HostChatRegisterBotResponse, HostChatSetRoomFooterError, HostChatSetRoomFooterRequest,
			HostChatSetRoomFooterResponse, HostChatSetRoomMetadataError,
			HostChatSetRoomMetadataRequest, HostChatSetRoomMetadataResponse,
			HostChatSetRoomPreviewError, HostChatSetRoomPreviewRequest,
			HostChatSetRoomPreviewResponse, HostChatUpdateFeedError, HostChatUpdateFeedRequest,
			HostChatUpdateFeedResponse,
		},
	},
};

use crate::{
	platform::{
		ChatFeedOutcome, ChatFieldError, ChatPlatform, ChatRoomChangeOutcome, ChatRoomState,
		normalize_chat_identifier, validate_chat_custom_type, validate_chat_feed_update,
		validate_chat_icon, validate_chat_message_content, validate_chat_name,
		validate_chat_resource, validate_chat_room_metadata, validate_chat_room_preview,
	},
	runtime::{
		AccountHolder, ChatHandler, ProductConnection, ProductRuntimeHost, versioning::version,
	},
};

/// The participant id of the host's user, which a product cannot write as.
const USER_PARTICIPANT_ID: &str = "user";

/// The fields that a product makes valid when it sends less content.
/// `MessageTooLarge` names no field, so it can describe only these. `payload`
/// is the payload of a `Custom` message or message body.
const CHAT_SIZED_CONTENT_FIELDS: [&str; 2] = ["text", "payload"];

#[async_trait::async_trait]
impl<H: AccountHolder> Chat for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "chat.create_room"))]
	async fn create_room(
		&self,
		_cx: &CallContext,
		request: HostChatCreateRoomRequest,
	) -> Result<HostChatCreateRoomResponse, CallError<HostChatCreateRoomError>> {
		// A v0.1 product names the room with its own `roomId` in every later
		// call, and its answer carries no other id. So its room keeps that id.
		// Only a v0.2 request gets the id that the host derives.
		let product_names_room = matches!(request, HostChatCreateRoomRequest::V1(_));
		version(request)
			.exec(|mut request| async move {
				let platform = self.connection.chat_platform()?;
				let field = if product_names_room { "roomId" } else { "roomIdSource" };
				request.room_id_source = normalize_chat_identifier(field, &request.room_id_source)?;
				request.name = validate_chat_name("name", &request.name)?;
				// RFC 0002 makes the icon of a v0.2 room a resource. A v0.1
				// product keeps the icon rules it was built against.
				let validate_icon =
					if product_names_room { validate_chat_icon } else { validate_chat_resource };
				request.icon = validate_icon("icon", &request.icon)?;
				let room_id = if product_names_room {
					request.room_id_source.clone()
				} else {
					self.connection.product.product_id.chat_room_id(&request.room_id_source)
				};
				let status = platform
					.create_chat_room(&self.connection.product, room_id.clone(), request)
					.await
					.map_err(CallError::Domain)?;
				Ok(latest::HostChatCreateRoomResponse { status, room_id })
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "chat.register_bot"))]
	async fn register_bot(
		&self,
		_cx: &CallContext,
		request: HostChatRegisterBotRequest,
	) -> Result<HostChatRegisterBotResponse, CallError<HostChatRegisterBotError>> {
		version(request)
			.exec(|mut request| async move {
				let platform = self.connection.chat_platform()?;
				request.bot_id = normalize_chat_identifier("botId", &request.bot_id)?;
				request.name = validate_chat_name("name", &request.name)?;
				request.icon = validate_chat_icon("icon", &request.icon)?;
				platform
					.register_chat_bot(&self.connection.product, request)
					.await
					.map_err(CallError::Domain)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "chat.list_subscribe"))]
	async fn list_subscribe(
		&self,
		_cx: &CallContext,
		request: HostChatListSubscribeRequest,
	) -> Subscription<HostChatListSubscribeItem, CallError<HostChatListSubscribeError>> {
		version(request)
			.exec(|()| async move {
				let platform = match self.connection.chat_platform::<latest::GenericError>() {
					Ok(platform) => platform,
					Err(error) => return Subscription::interrupted(error),
				};
				Subscription::new(platform.subscribe_chat_rooms(&self.connection.product).map(
					|item| {
						item.map_err(|error| {
							warn!(reason = %error.reason, "chat room list platform stream failed");
							CallError::HostFailure { reason: error.reason }
						})
					},
				))
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "chat.post_message"))]
	async fn post_message(
		&self,
		_cx: &CallContext,
		request: HostChatPostMessageRequest,
	) -> Result<HostChatPostMessageResponse, CallError<HostChatPostMessageError>> {
		version(request)
			.exec(|mut request| async move {
				let platform = self.connection.chat_platform()?;
				// Apply the normalization of `create_room`, so each spelling of
				// a room id finds the stored room.
				request.room_id = normalize_chat_identifier("roomId", &request.room_id)?;
				// The product writes the content and the host shows it. Thus
				// the core screens the content as it screens the room fields.
				request.payload = validate_chat_message_content(request.payload)?;
				request.alt = request
					.alt
					.map(|alt| validate_chat_name("alt", &alt))
					.transpose()?
					.filter(|alt| !alt.is_empty())
					.filter(|_| matches!(request.payload, latest::ChatMessageContent::Custom(_)));
				let room = platform
					.chat_room(&self.connection.product, request.room_id.clone())
					.await
					.map_err(room_host_error)?;
				// A room that keeps its messages in the product takes them
				// through `update_feed`, so it takes no posted message.
				if matches!(room, ChatRoomState::Hosted { config } if config.product_source) {
					return Err(CallError::Denied);
				}
				platform
					.post_chat_message(&self.connection.product, request)
					.await
					.map_err(CallError::Domain)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "chat.action_subscribe"))]
	async fn action_subscribe(
		&self,
		_cx: &CallContext,
		request: HostChatActionSubscribeRequest,
	) -> Subscription<HostChatActionSubscribeItem, CallError<HostChatActionSubscribeError>> {
		version(request).exec(|()| async move { self.connection.subscribe_chat_actions() }).await
	}

	/// The footer error has no bot variant: a room the product does not host
	/// is, for the footer, a room it did not create. It has no variant for a
	/// room id that fails the screen or a room the host cannot read either,
	/// so both answer `Unknown` with the reason, and the footer reads the room
	/// itself.
	#[instrument(skip_all, fields(runtime.method = "chat.set_room_footer"))]
	async fn set_room_footer(
		&self,
		_cx: &CallContext,
		request: HostChatSetRoomFooterRequest,
	) -> Result<HostChatSetRoomFooterResponse, CallError<HostChatSetRoomFooterError>> {
		version(request)
			.exec(|mut request| async move {
				let platform = self.connection.chat_platform()?;
				if let latest::ChatRoomFooter::Card(card) = request.footer {
					request.footer = latest::ChatRoomFooter::Card(latest::ChatCustomMessage {
						message_type: validate_chat_custom_type(&card.message_type, &card.payload)?,
						..card
					});
				}
				request.room_id = normalize_chat_identifier("roomId", &request.room_id)?;
				let unknown = |error: latest::GenericError| {
					CallError::Domain(latest::HostChatSetRoomFooterError::Unknown {
						reason: error.reason,
					})
				};
				let room = platform
					.chat_room(&self.connection.product, request.room_id.clone())
					.await
					.map_err(unknown)?;
				match room {
					ChatRoomState::Hosted { .. } => {},
					ChatRoomState::Unknown | ChatRoomState::Bot => {
						return Err(CallError::Domain(latest::HostChatSetRoomFooterError::UnknownRoom));
					},
				}
				platform
					.set_chat_room_footer(&self.connection.product, request)
					.await
					.map_err(unknown)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "chat.set_room_metadata"))]
	async fn set_room_metadata(
		&self,
		_cx: &CallContext,
		request: HostChatSetRoomMetadataRequest,
	) -> Result<HostChatSetRoomMetadataResponse, CallError<HostChatSetRoomMetadataError>> {
		version(request)
			.exec(|mut request| async move {
				let platform = self.connection.chat_platform()?;
				request.metadata = validate_chat_room_metadata(request.metadata)?;
				let (room_id, room) = self.room(&*platform, &request.room_id).await?;
				request.room_id = room_id;
				match room {
					ChatRoomState::Hosted { .. } => {},
					ChatRoomState::Unknown => {
						return Err(CallError::Domain(
							latest::HostChatSetRoomMetadataError::UnknownRoom,
						));
					},
					ChatRoomState::Bot => {
						return Err(CallError::Domain(
							latest::HostChatSetRoomMetadataError::NotRoomHost,
						));
					},
				}
				room_change(
					platform.set_chat_room_metadata(&self.connection.product, request).await,
				)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "chat.set_room_preview"))]
	async fn set_room_preview(
		&self,
		_cx: &CallContext,
		request: HostChatSetRoomPreviewRequest,
	) -> Result<HostChatSetRoomPreviewResponse, CallError<HostChatSetRoomPreviewError>> {
		version(request)
			.exec(|mut request| async move {
				let platform = self.connection.chat_platform()?;
				request.preview = validate_chat_room_preview(request.preview)?;
				let (room_id, room) = self.room(&*platform, &request.room_id).await?;
				request.room_id = room_id;
				let config = match room {
					ChatRoomState::Hosted { config } => config,
					ChatRoomState::Unknown => {
						return Err(CallError::Domain(
							latest::HostChatSetRoomPreviewError::UnknownRoom,
						));
					},
					ChatRoomState::Bot => {
						return Err(CallError::Domain(
							latest::HostChatSetRoomPreviewError::NotRoomHost,
						));
					},
				};
				// In a room that the host stores, the host shows the messages and
				// reactions of the user from its own store.
				if !config.product_source && preview_shows_the_user(&request.preview) {
					return Err(CallError::Domain(latest::HostChatSetRoomPreviewError::NotOwner));
				}
				room_change(platform.set_chat_room_preview(&self.connection.product, request).await)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "chat.delete_room"))]
	async fn delete_room(
		&self,
		_cx: &CallContext,
		request: HostChatDeleteRoomRequest,
	) -> Result<HostChatDeleteRoomResponse, CallError<HostChatDeleteRoomError>> {
		version(request)
			.exec(|mut request| async move {
				let platform = self.connection.chat_platform()?;
				let (room_id, room) = self.room(&*platform, &request.room_id).await?;
				request.room_id = room_id;
				match room {
					// The host deletes a room that does not exist without an
					// error, so a product can send a delete again when it lost
					// the answer. A room that a stale list leaves out is still
					// deleted.
					ChatRoomState::Hosted { .. } | ChatRoomState::Unknown => {},
					ChatRoomState::Bot => {
						return Err(CallError::Domain(
							latest::HostChatDeleteRoomError::NotRoomHost,
						));
					},
				}
				room_change(platform.delete_chat_room(&self.connection.product, request).await)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "chat.update_feed"))]
	async fn update_feed(
		&self,
		_cx: &CallContext,
		request: HostChatUpdateFeedRequest,
	) -> Result<HostChatUpdateFeedResponse, CallError<HostChatUpdateFeedError>> {
		version(request)
			.exec(|mut request| async move {
				let platform = self.connection.chat_platform()?;
				request.update = validate_chat_feed_update(request.update)?;
				let (room_id, room) = self.room(&*platform, &request.room_id).await?;
				request.room_id = room_id;
				let config = match room {
					ChatRoomState::Hosted { config } => config,
					ChatRoomState::Unknown => {
						return Err(CallError::Domain(latest::HostChatUpdateFeedError::UnknownRoom));
					},
					ChatRoomState::Bot => {
						return Err(CallError::Domain(latest::HostChatUpdateFeedError::NotRoomHost));
					},
				};
				let persist = !config.product_source;
				// In a room that the host stores, the user writes and reacts
				// only through the host. A product cannot write or react as the
				// user.
				if persist && names_the_user(&request.update) {
					return Err(CallError::Domain(latest::HostChatUpdateFeedError::NotOwner));
				}
				let outcome = platform
					.update_chat_feed(&self.connection.product, request, persist)
					.await
					.map_err(room_host_error)?;
				feed_outcome(outcome)
			})
			.await
	}
}

/// The answer to the product for what the host did with a feed update. A host
/// that does not serve feed updates answers `Unsupported`, so a product can
/// tell it from a failure worth a retry.
fn feed_outcome(
	outcome: ChatFeedOutcome,
) -> Result<(), CallError<latest::HostChatUpdateFeedError>> {
	let refusal = match outcome {
		ChatFeedOutcome::Applied => return Ok(()),
		ChatFeedOutcome::UnknownMessage => latest::HostChatUpdateFeedError::UnknownMessage,
		ChatFeedOutcome::DuplicateMessage => latest::HostChatUpdateFeedError::DuplicateMessage,
		ChatFeedOutcome::NotOwner => latest::HostChatUpdateFeedError::NotOwner,
		ChatFeedOutcome::Unsupported => return Err(CallError::Unsupported),
	};
	Err(CallError::Domain(refusal))
}

/// Whether `update` names the host's user as the author of a message, of the
/// message that a reply quotes, of a reaction, or of a reaction that a
/// message's summaries count.
fn names_the_user(update: &latest::ChatFeedUpdate) -> bool {
	match update {
		latest::ChatFeedUpdate::New(message) | latest::ChatFeedUpdate::Replaced(message) => {
			shows_the_user(message)
		},
		latest::ChatFeedUpdate::ReactionPlaced { participant_id, .. } |
		latest::ChatFeedUpdate::ReactionRemoved { participant_id, .. } => {
			participant_id == USER_PARTICIPANT_ID
		},
		latest::ChatFeedUpdate::Edited { .. } |
		latest::ChatFeedUpdate::StatusChanged { .. } |
		latest::ChatFeedUpdate::Deleted { .. } => false,
	}
}

/// Whether the host's user wrote `message` or the message that it quotes, or
/// reacted to it as its reaction summaries say.
fn shows_the_user(message: &latest::ChatMessage) -> bool {
	let quotes_the_user = message
		.reply
		.as_ref()
		.and_then(|reply| reply.preview.as_ref())
		.is_some_and(|preview| preview.origin.participant_id == USER_PARTICIPANT_ID);
	let user_reacted = message.reactions.iter().any(|reaction| reaction.reacted_by_user);
	message.origin.participant_id == USER_PARTICIPANT_ID || quotes_the_user || user_reacted
}

/// Whether `preview` shows a message or a reaction of the host's user.
fn preview_shows_the_user(preview: &latest::ChatRoomPreview) -> bool {
	let by_user =
		|message: &latest::ChatPreviewMessage| message.origin.participant_id == USER_PARTICIPANT_ID;
	let last_message = preview.last_message.as_ref().is_some_and(by_user);
	let last_reaction = preview
		.last_reaction
		.as_ref()
		.is_some_and(|reaction| reaction.by_user || reaction.message.as_ref().is_some_and(by_user));
	last_message || last_reaction
}

/// Report a host failure of a room-changing call.
fn room_host_error<E>(error: latest::GenericError) -> CallError<E> {
	CallError::HostFailure { reason: error.reason }
}

/// The answer to the product for what the host did with a change to a room. A
/// host that does not serve the request answers `Unsupported`, so a product
/// can tell it from a failure worth a retry.
fn room_change<E>(
	outcome: Result<ChatRoomChangeOutcome, latest::GenericError>,
) -> Result<(), CallError<E>> {
	match outcome {
		Ok(ChatRoomChangeOutcome::Applied) => Ok(()),
		Ok(ChatRoomChangeOutcome::Unsupported) => Err(CallError::Unsupported),
		Err(error) => Err(room_host_error(error)),
	}
}

/// A rejected field of `create_room` is `Unknown`, whose reason names the field.
impl From<ChatFieldError> for CallError<latest::HostChatCreateRoomError> {
	fn from(error: ChatFieldError) -> Self {
		CallError::Domain(latest::HostChatCreateRoomError::Unknown { reason: error.to_string() })
	}
}

/// A rejected field of `register_bot` is `Unknown`, whose reason names the field.
impl From<ChatFieldError> for CallError<latest::HostChatRegisterBotError> {
	fn from(error: ChatFieldError) -> Self {
		CallError::Domain(latest::HostChatRegisterBotError::Unknown { reason: error.to_string() })
	}
}

/// A rejected field of `post_message` is `Unknown`, and a size rejection of the
/// content is the size variant the protocol declares for it.
impl From<ChatFieldError> for CallError<latest::HostChatPostMessageError> {
	fn from(error: ChatFieldError) -> Self {
		CallError::Domain(match error {
			// `MessageTooLarge` names no field. Thus the core uses it only for the
			// content that a product can make smaller. Each other rejection uses
			// `Unknown`, and its reason names the field and its limit.
			ChatFieldError::TooLong { field, .. } if CHAT_SIZED_CONTENT_FIELDS.contains(&field) => {
				latest::HostChatPostMessageError::MessageTooLarge
			},
			error => latest::HostChatPostMessageError::Unknown { reason: error.to_string() },
		})
	}
}

/// A rejected field of `set_room_footer` is `Unknown`, whose reason names the
/// field.
impl From<ChatFieldError> for CallError<latest::HostChatSetRoomFooterError> {
	fn from(error: ChatFieldError) -> Self {
		CallError::Domain(latest::HostChatSetRoomFooterError::Unknown { reason: error.to_string() })
	}
}

/// A rejected field of a room change is a malformed frame.
impl From<ChatFieldError> for CallError<latest::HostChatSetRoomMetadataError> {
	fn from(error: ChatFieldError) -> Self {
		CallError::MalformedFrame { reason: error.to_string() }
	}
}

/// A rejected field of a room change is a malformed frame.
impl From<ChatFieldError> for CallError<latest::HostChatSetRoomPreviewError> {
	fn from(error: ChatFieldError) -> Self {
		CallError::MalformedFrame { reason: error.to_string() }
	}
}

/// A rejected field of a room change is a malformed frame.
impl From<ChatFieldError> for CallError<latest::HostChatDeleteRoomError> {
	fn from(error: ChatFieldError) -> Self {
		CallError::MalformedFrame { reason: error.to_string() }
	}
}

/// A rejected field of a room change is a malformed frame, and a size rejection
/// of the content is the size variant the protocol declares for it.
impl From<ChatFieldError> for CallError<latest::HostChatUpdateFeedError> {
	fn from(error: ChatFieldError) -> Self {
		match error {
			ChatFieldError::TooLong { field, .. } if CHAT_SIZED_CONTENT_FIELDS.contains(&field) => {
				CallError::Domain(latest::HostChatUpdateFeedError::MessageTooLarge)
			},
			error => CallError::MalformedFrame { reason: error.to_string() },
		}
	}
}

impl ProductConnection {
	/// Whether the declarations the host keeps for `room_id` declare `handler`.
	///
	/// The core asks a product a query only when they do. A room the product
	/// never created, or takes part in as a bot, declares no handler. Fails
	/// with the reason when this connection has no chat platform or the host
	/// cannot read its rooms.
	pub async fn chat_handler_declared(
		&self,
		room_id: String,
		handler: ChatHandler,
	) -> Result<bool, String> {
		let platform = self.native_chat_platform().map_err(|error| error.to_string())?;
		let declared = match handler {
			ChatHandler::Config(declared) => declared,
			ChatHandler::Undeclared => return Ok(true),
		};
		let room =
			platform.chat_room(&self.product, room_id).await.map_err(|error| error.reason)?;
		Ok(match room {
			ChatRoomState::Hosted { config } => declared(&config),
			ChatRoomState::Unknown | ChatRoomState::Bot => false,
		})
	}
}

impl<H: AccountHolder> ProductRuntimeHost<H> {
	/// The normalized id of a room that a call changes, and how the product
	/// takes part in it.
	///
	/// The id gets the normalization of `create_room`, so each spelling of a
	/// room id finds the stored room. The core reads the room from the host
	/// once for each call, so every host answers a room the product never
	/// created, or joined only as a bot, the same way.
	async fn room<E>(
		&self,
		platform: &dyn ChatPlatform,
		room_id: &str,
	) -> Result<(String, ChatRoomState), CallError<E>>
	where
		CallError<E>: From<ChatFieldError>,
	{
		let room_id = normalize_chat_identifier("roomId", room_id)?;
		let room = platform
			.chat_room(&self.connection.product, room_id.clone())
			.await
			.map_err(room_host_error)?;
		Ok((room_id, room))
	}
}

#[cfg(test)]
mod tests;
