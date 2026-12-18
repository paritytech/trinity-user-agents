//! What the answer of a product to one user action means for a room the host
//! stores, and which status changes of a message of the user the host keeps.

use crate::{
	CallError,
	latest::{ChatMessageStatus, ProductChatUserActionError, ProductChatUserActionResponse},
};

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
	let refused = |reason| ChatUserActionVerdict::Refused { reason };
	match answer {
		Ok(ProductChatUserActionResponse::Acknowledged) => ChatUserActionVerdict::Accepted,
		Ok(ProductChatUserActionResponse::MessageCreated(_)) => {
			refused("the product created a message in a room the host stores")
		},
		Err(CallError::Domain(error)) => refused(refusal(&error)),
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
