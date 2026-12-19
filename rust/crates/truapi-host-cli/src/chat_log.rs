//! The chat transcript that `TRUAPI_CHAT_LOG` names: what a chat host of the
//! CLI accepted, one JSON object per line.
//!
//! A product-visible error alone cannot tell "the core rejected this before
//! any host saw it" apart from "the host was handed it and refused". The
//! in-memory host of `signing-host` and `pairing-host` refuses no message for
//! a room it has, so a battery reads its transcript for the first reading.
//! Through [`DevChatPlatform`], `dev` writes what the chat store of the core
//! accepted. That store refuses some content itself, so there a missing line
//! does not tell the two apart.
//!
//! A room id is unique only among the rooms of one product, so each line names
//! the product it came from.

use std::sync::{Arc, OnceLock};

use futures::stream::BoxStream;
use parity_scale_codec::Encode;
use serde_json::json;
use truapi::{
	CancellationToken,
	chat_store::SqliteChatStore,
	latest::{
		ChatFeedUpdate, ChatMessageBody, ChatRoomConfig, ChatRoomRegistrationStatus, GenericError,
		HostChatCreateRoomError, HostChatCreateRoomRequest, HostChatDeleteRoomRequest,
		HostChatListSubscribeItem, HostChatPostMessageError, HostChatPostMessageRequest,
		HostChatPostMessageResponse, HostChatRegisterBotError, HostChatRegisterBotRequest,
		HostChatRegisterBotResponse, HostChatSetRoomFooterRequest, HostChatSetRoomMetadataRequest,
		HostChatSetRoomPreviewRequest, HostChatUpdateFeedRequest,
	},
	platform::{
		ChatFeedOutcome, ChatPlatform, ChatRoomChangeOutcome, ChatRoomState, ProductContext,
		ProductId, chat_room_icon_text,
	},
};

use crate::transcript::Transcript;

/// The chat transcript, or none when no path was given.
pub struct ChatLog {
	transcript: Transcript,
}

impl ChatLog {
	/// The transcript at the path `TRUAPI_CHAT_LOG` names, if it names one.
	pub fn from_env() -> Self {
		Self::new(Transcript::from_env("TRUAPI_CHAT_LOG", "chat"))
	}

	/// The transcript `transcript`.
	pub fn new(transcript: Transcript) -> Self {
		Self { transcript }
	}

	/// Whether lines are written.
	pub fn is_on(&self) -> bool {
		self.transcript.is_configured()
	}

	/// A first-version message a product posted, under the id the host gave
	/// it.
	pub fn product_message(
		&self,
		product_id: &ProductId,
		message_id: &str,
		request: &HostChatPostMessageRequest,
	) {
		self.transcript.record(json!({
			"kind": "message",
			"productId": product_id,
			"messageId": message_id,
			"roomId": request.room_id,
			"author": "product",
			"variant": <&str>::from(&request.payload),
			// The payload as the host received it. A summary would let a
			// difference between what a product sent and what a host stored
			// hide behind the summary.
			"payload": hex::encode(request.payload.encode()),
			"alt": request.alt,
		}));
	}

	/// A message accepted from the chat page.
	///
	/// The host returns an id for a stored message. A product room answers
	/// only with an outcome, so its transcript has no message id.
	pub fn user_message(
		&self,
		product_id: &ProductId,
		room_id: &str,
		message_id: Option<&str>,
		body: &ChatMessageBody,
		reply_to: Option<&str>,
	) {
		self.transcript.record(json!({
			"kind": "message",
			"productId": product_id,
			"messageId": message_id,
			"roomId": room_id,
			"author": "person",
			"variant": body_variant(body),
			"payload": hex::encode(body.encode()),
			"replyTo": reply_to,
		}));
	}

	/// An accepted room (`kind` `room`) or bot (`kind` `bot`) registration.
	pub fn registration(
		&self,
		product_id: &ProductId,
		kind: &str,
		id: &str,
		name: &str,
		icon: &str,
	) {
		self.transcript.record(json!({
			"kind": kind,
			"productId": product_id,
			"id": id,
			"name": name,
			// Icons resolve before a host sees them, so record what arrived
			// rather than what the product typed.
			"icon": icon,
		}));
	}

	/// One declaration about a room, as the host received it.
	pub fn declaration<R: Encode>(
		&self,
		product_id: &ProductId,
		kind: &str,
		room_id: &str,
		request: &R,
	) {
		self.transcript.record(json!({
			"kind": kind,
			"productId": product_id,
			"roomId": room_id,
			"payload": hex::encode(request.encode()),
		}));
	}

	/// One change to the messages of a room that the host applied.
	pub fn feed(&self, product_id: &ProductId, request: &HostChatUpdateFeedRequest, persist: bool) {
		let (update, message_id) = feed_target(&request.update);
		self.transcript.record(json!({
			"kind": "feed",
			"productId": product_id,
			"roomId": request.room_id,
			"persist": persist,
			"update": update,
			"messageId": message_id,
			"payload": hex::encode(request.update.encode()),
		}));
	}
}

/// Serve the dev Worker's requests from the runtime's owner-scoped store.
///
/// The runtime takes a platform at construction but issues its store handle
/// only on installation. Bind it once before opening any connections.
pub struct DevChatPlatform {
	host: OnceLock<BoundStore>,
	log: Arc<ChatLog>,
}

struct BoundStore {
	store: Arc<SqliteChatStore>,
	retired: CancellationToken,
}

impl DevChatPlatform {
	/// Prepare a platform with an optional transcript of accepted calls.
	pub fn new(log: Arc<ChatLog>) -> Arc<Self> {
		Arc::new(Self { host: OnceLock::new(), log })
	}

	/// Bind the store for the lifetime of this platform. Never redirect an old Worker.
	#[must_use]
	pub fn bind(&self, store: Arc<SqliteChatStore>) -> bool {
		let retired = store.product_rooms().retired().clone();
		self.host.set(BoundStore { store, retired }).is_ok()
	}

	/// Ends the page connection when the runtime loses the store.
	pub fn retired(&self) -> Option<&CancellationToken> {
		self.host.get().map(|host| &host.retired)
	}

	/// The store shared by the Worker and the page.
	///
	/// # Panics
	/// Panics if the server accepted a connection before installation.
	pub fn store(&self) -> &SqliteChatStore {
		&self.host.get().expect("dev chat is bound before accepting connections").store
	}
}

#[async_trait::async_trait]
impl ChatPlatform for DevChatPlatform {
	async fn create_chat_room(
		&self,
		product: &ProductContext,
		room_id: String,
		request: HostChatCreateRoomRequest,
	) -> Result<ChatRoomRegistrationStatus, HostChatCreateRoomError> {
		if !self.log.is_on() {
			return self.store().create_chat_room(product, room_id, request).await;
		}
		let name = request.name.clone();
		let icon = chat_room_icon_text(request.icon.as_ref());
		let config = request.config.clone();
		let status = self.store().create_chat_room(product, room_id.clone(), request).await?;
		let product_id = &product.product_id;
		self.log.registration(product_id, "room", &room_id, &name, &icon);
		if config != ChatRoomConfig::default() {
			self.log.declaration(product_id, "config", &room_id, &config);
		}
		Ok(status)
	}

	async fn register_chat_bot(
		&self,
		product: &ProductContext,
		request: HostChatRegisterBotRequest,
	) -> Result<HostChatRegisterBotResponse, HostChatRegisterBotError> {
		if !self.log.is_on() {
			return self.store().register_chat_bot(product, request).await;
		}
		let (bot_id, name, icon) =
			(request.bot_id.clone(), request.name.clone(), request.icon.clone());
		let response = self.store().register_chat_bot(product, request).await?;
		self.log.registration(&product.product_id, "bot", &bot_id, &name, &icon);
		Ok(response)
	}

	async fn post_chat_message(
		&self,
		product: &ProductContext,
		request: HostChatPostMessageRequest,
	) -> Result<HostChatPostMessageResponse, HostChatPostMessageError> {
		if !self.log.is_on() {
			return self.store().post_chat_message(product, request).await;
		}
		let response = self.store().post_chat_message(product, request.clone()).await?;
		self.log.product_message(&product.product_id, &response.message_id, &request);
		Ok(response)
	}

	async fn set_chat_room_footer(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomFooterRequest,
	) -> Result<(), GenericError> {
		if !self.log.is_on() {
			return self.store().set_chat_room_footer(product, request).await;
		}
		self.store().set_chat_room_footer(product, request.clone()).await?;
		self.log.declaration(&product.product_id, "footer", &request.room_id, &request);
		Ok(())
	}

	fn subscribe_chat_rooms(
		&self,
		product: &ProductContext,
	) -> BoxStream<'static, Result<HostChatListSubscribeItem, GenericError>> {
		self.store().subscribe_chat_rooms(product)
	}

	async fn chat_room(
		&self,
		product: &ProductContext,
		room_id: String,
	) -> Result<ChatRoomState, GenericError> {
		self.store().chat_room(product, room_id).await
	}

	async fn set_chat_room_metadata(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomMetadataRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		if !self.log.is_on() {
			return self.store().set_chat_room_metadata(product, request).await;
		}
		let outcome = self.store().set_chat_room_metadata(product, request.clone()).await?;
		if outcome == ChatRoomChangeOutcome::Applied {
			self.log
				.declaration(&product.product_id, "metadata", &request.room_id, &request);
		}
		Ok(outcome)
	}

	async fn set_chat_room_preview(
		&self,
		product: &ProductContext,
		request: HostChatSetRoomPreviewRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		if !self.log.is_on() {
			return self.store().set_chat_room_preview(product, request).await;
		}
		let outcome = self.store().set_chat_room_preview(product, request.clone()).await?;
		if outcome == ChatRoomChangeOutcome::Applied {
			self.log.declaration(&product.product_id, "preview", &request.room_id, &request);
		}
		Ok(outcome)
	}

	async fn delete_chat_room(
		&self,
		product: &ProductContext,
		request: HostChatDeleteRoomRequest,
	) -> Result<ChatRoomChangeOutcome, GenericError> {
		if !self.log.is_on() {
			return self.store().delete_chat_room(product, request).await;
		}
		let outcome = self.store().delete_chat_room(product, request.clone()).await?;
		if outcome == ChatRoomChangeOutcome::Applied {
			self.log
				.declaration(&product.product_id, "deleteRoom", &request.room_id, &request);
		}
		Ok(outcome)
	}

	async fn update_chat_feed(
		&self,
		product: &ProductContext,
		request: HostChatUpdateFeedRequest,
		persist: bool,
	) -> Result<ChatFeedOutcome, GenericError> {
		if !self.log.is_on() {
			return self.store().update_chat_feed(product, request, persist).await;
		}
		let outcome = self.store().update_chat_feed(product, request.clone(), persist).await?;
		if outcome == ChatFeedOutcome::Applied {
			self.log.feed(&product.product_id, &request, persist);
		}
		Ok(outcome)
	}
}

/// The name of the variant of `body`.
fn body_variant(body: &ChatMessageBody) -> &'static str {
	match body {
		ChatMessageBody::Text { .. } => "Text",
		ChatMessageBody::RichText { .. } => "RichText",
		ChatMessageBody::Event(_) => "Event",
		ChatMessageBody::Call(_) => "Call",
		ChatMessageBody::Payment(_) => "Payment",
		ChatMessageBody::Custom { .. } => "Custom",
	}
}

/// The variant name and the target message of a feed update.
fn feed_target(update: &ChatFeedUpdate) -> (&'static str, &str) {
	match update {
		ChatFeedUpdate::New(message) => ("New", &message.message_id),
		ChatFeedUpdate::Edited { message_id, .. } => ("Edited", message_id),
		ChatFeedUpdate::Replaced(message) => ("Replaced", &message.message_id),
		ChatFeedUpdate::ReactionPlaced { message_id, .. } => ("ReactionPlaced", message_id),
		ChatFeedUpdate::ReactionRemoved { message_id, .. } => ("ReactionRemoved", message_id),
		ChatFeedUpdate::StatusChanged { message_id, .. } => ("StatusChanged", message_id),
		ChatFeedUpdate::Deleted { message_id } => ("Deleted", message_id),
	}
}

#[cfg(test)]
mod tests;
