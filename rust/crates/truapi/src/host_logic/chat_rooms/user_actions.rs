//! What the answer of a product to one user action means, for a room the host
//! stores and for a room the product stores, and which status changes of a
//! message of the user the host keeps.

use core::fmt;

use crate::{
	CallError,
	latest::{ChatMessageStatus, ProductChatUserActionError, ProductChatUserActionResponse},
};

/// The longest reason of a product the host shows, in characters.
const SHOWN_REASON_LIMIT: usize = 200;

/// What the host knows about one user action it sent to the product.
#[must_use]
#[derive(Debug, PartialEq)]
pub enum ChatUserActionVerdict {
	/// The product took the action. A new message is sent; nothing says yet
	/// that another participant has it.
	Accepted,
	/// The product did not take the action, or never received it. The host
	/// marks a new message failed and undoes an edit or a reaction.
	Refused {
		/// Why, for the log. It never holds text the product or the user
		/// wrote.
		reason: &'static str,
		/// The reason the product gave, for the user to read.
		product_reason: Option<ProductReason>,
	},
	/// The host cannot tell whether the product took the action: the answer
	/// did not arrive or did not decode. The host does not send the action
	/// again. It marks a new message failed, which a later receipt of
	/// delivery still moves on, and keeps an edit or a reaction.
	Unknown {
		/// Why, for the log.
		reason: &'static str,
	},
}

/// The reason a product gave for refusing an action, which the host shows the
/// user. It can quote what the user wrote, so its `Debug` hides the text and
/// it never reaches a log.
#[derive(Clone, PartialEq, Eq)]
pub struct ProductReason(String);

impl ProductReason {
	/// The reason to show for `text`, cut to a length a notice can hold, or
	/// `None` for a blank one.
	pub fn new(text: &str) -> Option<Self> {
		let text = text.trim();
		(!text.is_empty()).then(|| Self(text.chars().take(SHOWN_REASON_LIMIT).collect()))
	}

	/// The text to show.
	pub fn into_text(self) -> String {
		self.0
	}
}

impl fmt::Debug for ProductReason {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str("ProductReason(..)")
	}
}

/// The verdict on the answer of a product to a user action in a room the host
/// stores.
///
/// A product that created the message itself answered as for a room it keeps,
/// so it did not take the action as the host stores it. A framework error that
/// proves the product never applied the action, such as a request version it
/// does not decode, is a refusal. An error that leaves the outcome open is
/// unknown.
pub fn chat_user_action_verdict(
	answer: Result<ProductChatUserActionResponse, CallError<ProductChatUserActionError>>,
) -> ChatUserActionVerdict {
	let refused = |reason| ChatUserActionVerdict::Refused { reason, product_reason: None };
	match answer {
		Ok(ProductChatUserActionResponse::Acknowledged) => ChatUserActionVerdict::Accepted,
		Ok(ProductChatUserActionResponse::MessageCreated(_)) => {
			refused("the product created a message in a room the host stores")
		},
		Err(CallError::Domain(error)) => ChatUserActionVerdict::Refused {
			reason: refusal(&error),
			product_reason: match &error {
				ProductChatUserActionError::Rejected { reason } => ProductReason::new(reason),
				_ => None,
			},
		},
		Err(CallError::Denied) => refused("the product denied the action"),
		Err(CallError::Unsupported) => refused("the product takes no user action"),
		Err(CallError::Cancelled) => {
			ChatUserActionVerdict::Unknown { reason: "the request was cancelled"}
		},
		Err(CallError::MalformedFrame { .. }) => {
			ChatUserActionVerdict::Unknown { reason: "the answer did not decode"}
		},
		Err(CallError::HostFailure { .. }) => {
			ChatUserActionVerdict::Unknown { reason: "the call failed before an answer"}
		},
	}
}

/// The verdict on the answer of a product to a user action in a room the
/// product stores.
///
/// The product keeps the messages of the room, so `MessageCreated` and
/// `Acknowledged` both mean it took the action. An error reads as in a room
/// the host stores.
pub fn chat_product_room_action_verdict(
	answer: Result<ProductChatUserActionResponse, CallError<ProductChatUserActionError>>,
) -> ChatUserActionVerdict {
	match answer {
		Ok(_) => ChatUserActionVerdict::Accepted,
		Err(error) => chat_user_action_verdict(Err(error)),
	}
}

/// What the product's refusal names, without the reason it wrote, which can
/// quote what the user wrote.
fn refusal(error: &ProductChatUserActionError) -> &'static str {
	match error {
		ProductChatUserActionError::UnknownRoom => "the product knows no such room",
		ProductChatUserActionError::UnknownMessage => "the product knows no such message",
		ProductChatUserActionError::Rejected { .. } => "the product rejected the action",
		ProductChatUserActionError::NotAvailable => "the product takes no such action here",
	}
}

/// Whether a message of the user moves from `current` to `next`.
///
/// A status only moves forward: `Preparing`, then `Sent`, then `Delivered`,
/// then `Read`. A message fails only before another participant has it, and a
/// receipt of delivery or reading still applies to a message marked failed,
/// because it proves the message arrived. A repeated status changes nothing.
/// A product that took a message and then could not send it on marks it
/// failed after `Sent`.
pub fn chat_status_advances(current: ChatMessageStatus, next: ChatMessageStatus) -> bool {
	use ChatMessageStatus::*;
	match next {
		Preparing => false,
		Sent => current == Preparing,
		Failed => matches!(current, Preparing | Sent),
		Delivered => matches!(current, Preparing | Sent | Failed),
		Read => current != Read,
	}
}

#[cfg(test)]
mod tests;
