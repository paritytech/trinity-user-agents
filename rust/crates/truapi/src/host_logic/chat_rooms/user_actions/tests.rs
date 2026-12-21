use super::*;
use crate::latest::{ChatMessage, ChatMessageBody, ChatMessageOrigin};

/// Each status a message can have, in declaration order.
const STATUSES: [ChatMessageStatus; 5] = [
	ChatMessageStatus::Preparing,
	ChatMessageStatus::Sent,
	ChatMessageStatus::Delivered,
	ChatMessageStatus::Read,
	ChatMessageStatus::Failed,
];

#[test]
fn a_status_never_moves_back() {
	// A late `Sent` from the product's acknowledgement, or a `Delivered`
	// receipt that overtakes nothing, must not hide that the peer read the
	// message. A receipt still lifts a message marked failed, because the
	// message evidently arrived.
	let moves: Vec<(ChatMessageStatus, ChatMessageStatus)> = STATUSES
		.into_iter()
		.flat_map(|current| STATUSES.into_iter().map(move |next| (current, next)))
		.filter(|(current, next)| chat_status_advances(*current, *next))
		.collect();
	use ChatMessageStatus::*;
	assert_eq!(
		moves,
		[
			(Preparing, Sent),
			(Preparing, Delivered),
			(Preparing, Read),
			(Preparing, Failed),
			(Sent, Delivered),
			(Sent, Read),
			(Sent, Failed),
			(Delivered, Read),
			(Failed, Delivered),
			(Failed, Read),
		]
	);
}

#[test]
fn only_an_acknowledgement_accepts_an_action() {
	let created = ChatMessage {
		message_id: "m1".into(),
		origin: ChatMessageOrigin { participant_id: "user".into() },
		timestamp: 1,
		body: ChatMessageBody::Text { text: "hi".into() },
		status: ChatMessageStatus::Sent,
		reply: None,
		edited_at: None,
		reactions: vec![],
		request: false,
	};
	let verdicts: Vec<ChatUserActionVerdict> = vec![
		Ok(ProductChatUserActionResponse::Acknowledged),
		Ok(ProductChatUserActionResponse::MessageCreated(created)),
		Err(CallError::Domain(ProductChatUserActionError::Rejected { reason: "spam".into() })),
		Err(CallError::Unsupported),
		Err(CallError::Denied),
		Err(CallError::HostFailure { reason: "worker stopped".into() }),
		Err(CallError::MalformedFrame { reason: "bad answer".into() }),
		Err(CallError::Cancelled),
	]
	.into_iter()
	.map(chat_user_action_verdict)
	.collect();
	let refused = |reason| ChatUserActionVerdict::Refused { reason, product_reason: None };
	let unknown = |reason| ChatUserActionVerdict::Unknown { reason };
	assert_eq!(
		verdicts,
		[
			ChatUserActionVerdict::Accepted,
			refused("the product created a message in a room the host stores"),
			ChatUserActionVerdict::Refused {
				reason: "the product rejected the action",
				product_reason: ProductReason::new("spam"),
			},
			refused("the product takes no user action"),
			refused("the product denied the action"),
			unknown("the call failed before an answer"),
			unknown("the answer did not decode"),
			unknown("the request was cancelled"),
		]
	);
}

// The product keeps the messages of its room, so the message it created is the
// message the user sent, while every error means what it means in a room the
// host stores.
#[test]
fn a_created_message_accepts_an_action_in_a_room_the_product_stores() {
	let created = ChatMessage {
		message_id: "m1".into(),
		origin: ChatMessageOrigin { participant_id: "user".into() },
		timestamp: 1,
		body: ChatMessageBody::Text { text: "hi".into() },
		status: ChatMessageStatus::Sent,
		reply: None,
		edited_at: None,
		reactions: vec![],
		request: false,
	};
	let verdicts: Vec<ChatUserActionVerdict> = vec![
		Ok(ProductChatUserActionResponse::Acknowledged),
		Ok(ProductChatUserActionResponse::MessageCreated(created)),
		Err(CallError::Domain(ProductChatUserActionError::NotAvailable)),
		Err(CallError::HostFailure { reason: "worker stopped".into() }),
	]
	.into_iter()
	.map(chat_product_room_action_verdict)
	.collect();
	assert_eq!(
		verdicts,
		[
			ChatUserActionVerdict::Accepted,
			ChatUserActionVerdict::Accepted,
			ChatUserActionVerdict::Refused {
				reason: "the product takes no such action here",
				product_reason: None,
			},
			ChatUserActionVerdict::Unknown { reason: "the call failed before an answer" },
		]
	);
}

#[test]
fn a_reason_to_show_is_trimmed_bounded_and_kept_out_of_the_log() {
	let long = "x".repeat(SHOWN_REASON_LIMIT + 10);
	let shown = ProductReason::new(&long).map(ProductReason::into_text);

	assert_eq!(
		(
			ProductReason::new("  too long  ").map(ProductReason::into_text),
			ProductReason::new(" \n "),
			shown.map(|text| text.chars().count()),
			format!("{:?}", ProductReason::new("a secret")),
		),
		(Some("too long".into()), None, Some(SHOWN_REASON_LIMIT), "Some(ProductReason(..))".into())
	);
}
