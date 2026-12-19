//! How the host reaches the product of a room that keeps its messages.

use futures::future::BoxFuture;
use truapi::{
	CallError, ProductId,
	latest::{
		ProductChatMessagesQueryRequest, ProductChatMessagesQueryResponse, ProductChatQueryError,
		ProductChatReactionsQueryRequest, ProductChatReactionsQueryResponse,
		ProductChatUserActionError, ProductChatUserActionRequest, ProductChatUserActionResponse,
	},
};

use crate::runtime::WorkerHold;

/// The answer of a product to one page query, screened.
pub type ProductRoomPageAnswer =
	Result<ProductChatMessagesQueryResponse, CallError<ProductChatQueryError>>;

/// The answer of a product to one user action, screened.
pub type ProductRoomActionAnswer =
	Result<ProductChatUserActionResponse, CallError<ProductChatUserActionError>>;

/// The answer of a product to who reacted to one message, screened.
pub type ProductRoomReactionsAnswer =
	Result<ProductChatReactionsQueryResponse, CallError<ProductChatQueryError>>;

/// Reaches the Worker of the product of a room that keeps its messages.
///
/// The runtime that sends the user actions of the chat store installs it, so
/// the store reaches the product the same way for both kinds of room.
pub trait ProductRoomLink: Send + Sync {
	/// Ask the product for one page of a room that keeps its messages in the
	/// product; any other room answers `NotAvailable` without asking. The
	/// answer holds no more messages than the request asks, and every
	/// message passed the screen of a feed message; any other answer fails
	/// with `MalformedFrame`.
	fn messages_page(
		&self,
		product_id: &ProductId,
		request: ProductChatMessagesQueryRequest,
	) -> BoxFuture<'static, ProductRoomPageAnswer>;

	/// Tell the product what the user did in a room, after the earlier
	/// actions of the user for that product, and take its one answer.
	///
	/// The product hears of the action only while the room keeps its
	/// messages in the product under configuration `generation`, the one the
	/// screen showed when the user acted; otherwise the answer is
	/// `NotAvailable`. A created message passed the screen of a feed message.
	fn user_action(
		&self,
		product_id: &ProductId,
		generation: u32,
		request: ProductChatUserActionRequest,
	) -> BoxFuture<'static, ProductRoomActionAnswer>;

	/// Ask the product who reacted to one message of a room that declares
	/// `reaction_details`; any other room answers `NotAvailable` without
	/// asking. Each participant id and emoji passed the screen of a feed
	/// reaction.
	fn reactions(
		&self,
		product_id: &ProductId,
		request: ProductChatReactionsQueryRequest,
	) -> BoxFuture<'static, ProductRoomReactionsAnswer>;

	/// Keep the product's Worker running until the hold is dropped. `None`
	/// for a product the host cannot start.
	fn hold_worker(&self, product_id: &ProductId) -> Option<WorkerHold>;
}
