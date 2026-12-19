//! The outbox: the messages the user sent that the product does not have yet,
//! in a room whoever stores its messages.
//!
//! The host keeps each such message under the id it chose until the product
//! answers that it has it, and sends it again under that id until then. A
//! product answers a message whose id it already holds as it did the first
//! time, so the message is kept once however often it arrives. The messages
//! of a room go in the order the user sent them: one that has to go again
//! holds back the ones after it, and one that cannot go does not. An edit or a
//! reaction the user makes while the entry is in the outbox waits on the entry
//! and goes after the message and the changes before it.
//!
//! The answer of the product says only that it has the message, not that
//! another participant has it: delivery and reading arrive later as status
//! changes of the message.
//!
//! The outbox keeps only what has not reached the product. Once the product
//! has a message and every change of the user on it, the entry goes. In a room
//! the product keeps, the product's pages show the message from then on, so
//! the host never keeps a second history of that room.
//!
//! An entry belongs to the room as it was when the user acted: who stored its
//! messages and the configuration generation then, its
//! [`ChatOutboxBinding`]. It goes only while the room is still bound that way.
//! A `createRoom` that keeps the configuration ends only the registration of a
//! room the host stores, so its entries wait and go once it is registered
//! again. A `createRoom` that changes the configuration, even one changed back
//! later, makes them stale: nothing sends them on the new terms. A message the
//! product did not have yet fails and keeps its text; changes that waited on a
//! message it had go. A change already on its way still takes its answer, so
//! a refusal undoes it.
//!
//! These functions decide what one answer means, which action of a room goes
//! next, how it reaches the product, how long a room waits before it sends
//! again, and what the user sees while a message waits. They keep no state.

use core::time::Duration;

use super::ProductReason;
use crate::{
	CallError,
	latest::{
		ChatMessage, ChatMessageBody, ChatMessageOrigin, ChatMessageStatus, ChatReactionSummary,
		ChatReply, ChatRoomConfig, ChatUserAction, ProductChatUserActionError,
		ProductChatUserActionResponse,
	},
};

// The native screens show the reason as its text. A host shows it and never
// logs it, since it can quote what the user wrote.
#[cfg(not(target_arch = "wasm32"))]
uniffi::custom_type!(ProductReason, String, {
	lower: |reason| reason.into_text(),
	try_lift: |text| {
		ProductReason::new(&text)
			.ok_or_else(|| uniffi::deps::anyhow::anyhow!("a product reason is never blank"))
	},
});

/// Sends of one action in a row that the product does not settle before the
/// outbox stops sending it.
pub const CHAT_OUTBOX_REFUSAL_LIMIT: u32 = 5;

/// The wait before a room sends again after one send that did not settle.
/// Each further send that does not settle doubles it.
const FIRST_RETRY_DELAY: Duration = Duration::from_secs(2);

/// The longest wait before a room sends again.
const LONGEST_RETRY_DELAY: Duration = Duration::from_secs(60);

/// The participant id of the user of the host.
const USER_PARTICIPANT_ID: &str = "user";

/// Who stores the messages of a room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRoomStorage {
	/// The host stores them: `productSource` is off.
	Host,
	/// The product keeps them, and the host asks it for pages:
	/// `productSource` is on.
	Product,
}

impl From<&ChatRoomConfig> for ChatRoomStorage {
	fn from(config: &ChatRoomConfig) -> Self {
		if config.product_source { Self::Product } else { Self::Host }
	}
}

/// Who stored the messages of a room, and its configuration generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatOutboxBinding {
	/// Who stored the messages of the room.
	pub storage: ChatRoomStorage,
	/// The configuration generation of the room.
	pub generation: u32,
}

/// A message the user sent that the product does not have yet, or whose
/// later changes it does not have yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatOutboxEntry {
	/// The id the host chose. The product keeps the message under it.
	pub message_id: String,
	/// The room as it was when the user sent the message. The entry goes
	/// only while the room is bound the same way.
	pub binding: ChatOutboxBinding,
	/// Milliseconds since the Unix epoch when the user sent the message: the
	/// time `NewMessage` carries.
	pub sent_at: u64,
	/// The body the product has, or takes with `NewMessage`: what the user
	/// wrote, then each edit the product took.
	pub body: ChatMessageBody,
	/// The product's id of the message the user replied to.
	pub reply_to: Option<String>,
	/// The newest edit of the user that the product does not have yet.
	pub edit: Option<ChatOutboxEdit>,
	/// The reactions the user has on the message, in the order placed.
	pub reactions: Vec<String>,
	/// The reactions of the user that the product has.
	pub taken_reactions: Vec<String>,
	/// Where the message is.
	pub state: ChatOutboxState,
	/// Sends in a row of the action on its way that the product did not
	/// settle, up to [`CHAT_OUTBOX_REFUSAL_LIMIT`].
	pub refusals: u32,
}

/// The newest edit of a message of the outbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatOutboxEdit {
	/// The new body.
	pub body: ChatMessageBody,
	/// Milliseconds since the Unix epoch.
	pub edited_at: u64,
}

/// Where a message of the outbox is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatOutboxState {
	/// The product does not have the message. The host sends it, or waits to
	/// send it again.
	Sending,
	/// The product has the message. The changes of the user that wait for it
	/// go next.
	Taken,
	/// The message cannot go. It stays until the user sends it again or drops
	/// it, and it holds back no other message.
	Failed(ChatOutboxFailure),
}

/// Why a message of the outbox cannot go.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatOutboxFailure {
	/// The product refused the message. Sending it again gets the same answer.
	Refused {
		/// The reason the product gave, for the user to read.
		product_reason: Option<ProductReason>,
	},
	/// The host stopped after [`CHAT_OUTBOX_REFUSAL_LIMIT`] sends the product
	/// did not settle. Sending it again can succeed.
	GaveUp,
	/// The room changed its configuration before the product had the
	/// message. It does not go on the new terms: the user sends it again as a
	/// new message.
	Stale,
}

impl ChatOutboxFailure {
	/// Whether the user can send the message again with a chance of success.
	pub fn is_retryable(&self) -> bool {
		matches!(self, Self::GaveUp)
	}
}

/// What the user sees of a message of the outbox that the product does not
/// have: it is on its way, or it failed. The message shows `Preparing` or
/// `Failed` as its status too; this says why it failed and what the user can
/// do.
///
/// A failed message holds back no other. The user can discard it, retry it
/// when `retryable`, and send the text of a `Stale` one again as a new
/// message. The host never does any of these by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatOutboxStatus {
	/// The host sends the message, or waits to send it again.
	Sending,
	/// The message cannot go.
	Failed {
		/// Why.
		failure: ChatOutboxFailure,
		/// Whether sending it again under its id can succeed.
		retryable: bool,
	},
}

/// One message a view of a room shows, with what the outbox says of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatOutboxShown {
	/// The message, with the changes of the user that wait for it.
	pub message: ChatMessage,
	/// Set only for a message the view shows from the outbox, because it holds
	/// no copy of the product for it. A message the view holds shows as the
	/// product has it.
	pub outbox: Option<ChatOutboxStatus>,
}

/// What came of one send of an action of the outbox.
#[derive(Debug)]
pub enum ChatOutboxAttempt {
	/// The product answered.
	Answered(Box<Result<ProductChatUserActionResponse, CallError<ProductChatUserActionError>>>),
	/// No Worker of the product took the room in time. The action did not
	/// leave the host.
	NoWorker,
	/// A Worker of the product runs, but did not register the room in time.
	/// The action did not leave the host.
	NotRegistered,
	/// The product did not answer in time. It may have the action.
	NoAnswer,
}

/// What one attempt means for the action it sent.
#[must_use]
#[derive(Debug, PartialEq)]
pub enum ChatOutboxStep {
	/// The product took the action. For `NewMessage` in a room the product
	/// keeps, `created` is the message as the product stored it.
	Taken {
		/// The message the product stored.
		created: Option<Box<ChatMessage>>,
	},
	/// The product refused the action. Sending it again gets the same answer.
	Refused {
		/// Why, for the log. It never holds text the product or the user
		/// wrote.
		reason: &'static str,
		/// The reason the product gave, for the user to read.
		product_reason: Option<ProductReason>,
	},
	/// Send the action again later, under the same id, before the actions
	/// after it.
	Retry {
		/// Why, for the log.
		reason: &'static str,
		/// The new count of sends in a row the product did not settle.
		refusals: u32,
		/// What the room waits for before it sends again.
		after: ChatOutboxWait,
	},
	/// Stop sending the action: whether the product has it is unknown. A new
	/// message gets here after [`CHAT_OUTBOX_REFUSAL_LIMIT`] sends in a row
	/// the product did not settle, an edit or a reaction after one send the
	/// product may have applied.
	GaveUp {
		/// Why the last send did not settle, for the log.
		reason: &'static str,
	},
	/// Drop the entry: the product has no such room, in a room it keeps.
	Dropped,
}

/// What a room waits for before it sends again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatOutboxWait {
	/// The delay [`chat_outbox_retry_delay`] gives.
	Delay,
	/// A Worker of the product that takes the room.
	Worker,
}

/// How the next action of an entry reaches the product.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatOutboxRoute {
	/// Send it to the product as a user action.
	Send,
	/// Wait until a Worker of the product registers the room for user
	/// actions. The outbox never falls back to `MessagePosted`, so each
	/// message takes one route.
	AwaitRegistration,
	/// The room is no longer bound as the entry is: mark it stale with
	/// [`ChatOutboxEntry::make_stale`] and send nothing.
	Stale,
	/// Drop the entry: the host store no longer holds the message it sends.
	Drop,
}

/// What the host knows about a room and the message of an entry when the
/// entry's next action goes.
#[derive(Debug, Clone, Copy)]
pub struct ChatOutboxFacts {
	/// The room as it is now.
	pub room: ChatOutboxBinding,
	/// The room is registered for user actions since its latest declaration.
	pub registered: bool,
	/// The host store holds the message of the entry as the user's.
	pub stored: bool,
}

/// A change of the user the product refused, which the user's view undoes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatOutboxUndo {
	/// Show `body` again: the body the product has.
	Edit {
		/// The body the product has.
		body: ChatMessageBody,
	},
	/// Remove the reaction `emoji` of the user: the product refused to place
	/// it.
	RemoveReaction {
		/// The emoji.
		emoji: String,
	},
	/// Place the reaction `emoji` of the user again: the product refused to
	/// remove it.
	RestoreReaction {
		/// The emoji.
		emoji: String,
	},
}

/// How a step settled the action it answers.
enum Settled<'step> {
	Taken,
	Refused(Option<&'step ProductReason>),
	GaveUp,
}

impl ChatOutboxEntry {
	/// A message the user just sent in a room bound as `binding`, waiting to
	/// go.
	pub fn new(
		message_id: String,
		binding: ChatOutboxBinding,
		sent_at: u64,
		body: ChatMessageBody,
		reply_to: Option<String>,
	) -> Self {
		Self {
			message_id,
			binding,
			sent_at,
			body,
			reply_to,
			edit: None,
			reactions: Vec::new(),
			taken_reactions: Vec::new(),
			state: ChatOutboxState::Sending,
			refusals: 0,
		}
	}

	/// The action that goes next for this entry, or `None` when nothing
	/// waits: the message while the product does not have it, then the newest
	/// edit, then each reaction the product does not have as the user has
	/// it. A failed message sends nothing.
	pub fn next_action(&self) -> Option<ChatUserAction> {
		match &self.state {
			ChatOutboxState::Sending => Some(ChatUserAction::NewMessage {
				body: self.body.clone(),
				reply_to: self.reply_to.clone(),
				message_id: Some(self.message_id.clone()),
				timestamp: Some(self.sent_at),
			}),
			ChatOutboxState::Taken => self.next_change(),
			ChatOutboxState::Failed(_) => None,
		}
	}

	/// Whether the product has the message and every change of the user on
	/// it. The outbox then drops the entry.
	pub fn is_done(&self) -> bool {
		matches!(self.state, ChatOutboxState::Taken) && self.next_change().is_none()
	}

	/// Keep `body` as the newest edit of the user. It goes after the message
	/// and after the edits before it.
	pub fn edit(&mut self, body: ChatMessageBody, edited_at: u64) {
		self.change(|entry| {
			entry.edit = Some(ChatOutboxEdit { body, edited_at });
			true
		});
	}

	/// Place the reaction `emoji` of the user. Answers whether the user did
	/// not have it yet.
	pub fn place_reaction(&mut self, emoji: &str) -> bool {
		self.change(|entry| {
			if entry.reactions.iter().any(|placed| placed == emoji) {
				return false;
			}
			entry.reactions.push(emoji.to_owned());
			true
		})
	}

	/// Remove the reaction `emoji` of the user. Answers whether the user had
	/// it.
	pub fn remove_reaction(&mut self, emoji: &str) -> bool {
		self.change(|entry| {
			let placed = entry.reactions.len();
			entry.reactions.retain(|reaction| reaction != emoji);
			entry.reactions.len() != placed
		})
	}

	/// Give up what the entry still sends, because the room is no longer
	/// bound as it is. A message the product did not have fails and keeps its
	/// text; the changes that waited on a message the product had go, and
	/// [`Self::is_done`] then holds.
	pub fn make_stale(&mut self) {
		match self.state {
			ChatOutboxState::Sending => {
				self.state = ChatOutboxState::Failed(ChatOutboxFailure::Stale)
			},
			ChatOutboxState::Taken => {
				self.edit = None;
				self.reactions = self.taken_reactions.clone();
			},
			ChatOutboxState::Failed(_) => {},
		}
		self.refusals = 0;
	}

	/// Send a failed message again. Answers whether its failure allows it.
	pub fn retry(&mut self) -> bool {
		match &self.state {
			ChatOutboxState::Failed(failure) if failure.is_retryable() => {
				self.state = ChatOutboxState::Sending;
				self.refusals = 0;
				true
			},
			ChatOutboxState::Sending | ChatOutboxState::Taken | ChatOutboxState::Failed(_) => false,
		}
	}

	/// Write `step`, what came of sending `sent`. Answers what the user's
	/// view undoes, if anything.
	///
	/// A change the user replaced while `sent` was on its way stays: the
	/// step decides only what `sent` still stands for, and a `Retry` counts
	/// only while `sent` is still the next action. A `Dropped` step changes
	/// nothing; the caller drops the entry.
	pub fn settle(
		&mut self,
		sent: &ChatUserAction,
		step: &ChatOutboxStep,
	) -> Option<ChatOutboxUndo> {
		let settled = match step {
			ChatOutboxStep::Retry { refusals, .. } => {
				if self.next_action().as_ref() == Some(sent) {
					self.refusals = *refusals;
				}
				return None;
			},
			ChatOutboxStep::Dropped => return None,
			ChatOutboxStep::Taken { .. } => Settled::Taken,
			ChatOutboxStep::Refused { product_reason, .. } => {
				Settled::Refused(product_reason.as_ref())
			},
			ChatOutboxStep::GaveUp { .. } => Settled::GaveUp,
		};
		self.refusals = 0;
		match sent {
			ChatUserAction::NewMessage { .. } => {
				if matches!(self.state, ChatOutboxState::Sending) {
					self.state = match settled {
						Settled::Taken => ChatOutboxState::Taken,
						Settled::Refused(product_reason) => {
							ChatOutboxState::Failed(ChatOutboxFailure::Refused {
								product_reason: product_reason.cloned(),
							})
						},
						Settled::GaveUp => ChatOutboxState::Failed(ChatOutboxFailure::GaveUp),
					};
				}
				None
			},
			ChatUserAction::EditMessage { body, .. } => {
				let current = self.edit.as_ref().is_some_and(|edit| edit.body == *body);
				if current {
					self.edit = None;
				}
				match settled {
					Settled::Taken | Settled::GaveUp => {
						self.body = body.clone();
						None
					},
					Settled::Refused(_) => {
						current.then(|| ChatOutboxUndo::Edit { body: self.body.clone() })
					},
				}
			},
			ChatUserAction::ReactionPlaced { emoji, .. } => match settled {
				Settled::Taken | Settled::GaveUp => {
					if !self.taken_reactions.contains(emoji) {
						self.taken_reactions.push(emoji.clone());
					}
					None
				},
				Settled::Refused(_) => self
					.remove_reaction(emoji)
					.then(|| ChatOutboxUndo::RemoveReaction { emoji: emoji.clone() }),
			},
			ChatUserAction::ReactionRemoved { emoji, .. } => match settled {
				Settled::Taken | Settled::GaveUp => {
					self.taken_reactions.retain(|taken| taken != emoji);
					None
				},
				Settled::Refused(_) => self
					.place_reaction(emoji)
					.then(|| ChatOutboxUndo::RestoreReaction { emoji: emoji.clone() }),
			},
			_ => None,
		}
	}

	/// What the user sees of the message while the product does not have it,
	/// or `None` once it has it.
	pub fn status(&self) -> Option<ChatOutboxStatus> {
		match &self.state {
			ChatOutboxState::Sending => Some(ChatOutboxStatus::Sending),
			ChatOutboxState::Taken => None,
			ChatOutboxState::Failed(failure) => Some(ChatOutboxStatus::Failed {
				failure: failure.clone(),
				retryable: failure.is_retryable(),
			}),
		}
	}

	/// The message as the user sees it while the product's copy is not in
	/// view: the user's, at the time the user sent it, with the changes that
	/// wait for it.
	pub fn pending_message(&self) -> ChatMessage {
		let status = match &self.state {
			ChatOutboxState::Sending => ChatMessageStatus::Preparing,
			ChatOutboxState::Taken => ChatMessageStatus::Sent,
			ChatOutboxState::Failed(_) => ChatMessageStatus::Failed,
		};
		let mut message = ChatMessage {
			message_id: self.message_id.clone(),
			origin: ChatMessageOrigin { participant_id: USER_PARTICIPANT_ID.to_owned() },
			timestamp: self.sent_at,
			body: self.body.clone(),
			status,
			reply: self.reply_to.clone().map(|message_id| ChatReply { message_id, preview: None }),
			edited_at: None,
			reactions: Vec::new(),
			request: false,
		};
		self.show_changes(&mut message);
		message
	}

	/// Show on `message`, the copy of this message in view, the changes of
	/// the user that the product does not have yet: the newest edit, and the
	/// reactions as the user has them.
	pub fn show_changes(&self, message: &mut ChatMessage) {
		if let Some(edit) = &self.edit {
			message.body = edit.body.clone();
			message.edited_at = Some(edit.edited_at);
		}
		for emoji in self.reactions.iter().chain(&self.taken_reactions) {
			set_user_reaction(&mut message.reactions, emoji, self.reactions.contains(emoji));
		}
	}

	/// Apply a change of the user. An action that replaces the one that would
	/// have gone next starts its count of refusals again.
	fn change(&mut self, change: impl FnOnce(&mut Self) -> bool) -> bool {
		let before = self.next_action();
		let changed = change(self);
		if self.next_action() != before {
			self.refusals = 0;
		}
		changed
	}

	/// The change that goes next once the product has the message.
	fn next_change(&self) -> Option<ChatUserAction> {
		let message_id = self.message_id.clone();
		if let Some(edit) = &self.edit {
			return Some(ChatUserAction::EditMessage { message_id, body: edit.body.clone() });
		}
		let placed = self.reactions.iter().find(|emoji| !self.taken_reactions.contains(emoji));
		if let Some(emoji) = placed {
			return Some(ChatUserAction::ReactionPlaced { message_id, emoji: emoji.clone() });
		}
		let removed = self.taken_reactions.iter().find(|emoji| !self.reactions.contains(emoji));
		removed.map(|emoji| ChatUserAction::ReactionRemoved { message_id, emoji: emoji.clone() })
	}
}

/// What `attempt`, one send of `action` from the outbox of a room `storage`
/// stores, means. `refusals` counts the sends of the action before it that
/// the product did not settle.
///
/// A product that takes the action settles it. A definite refusal, such as a
/// `Rejected` answer or a message created in a room the host stores, settles
/// it for good. A product that has no such room, in a room it keeps, drops
/// the entry. An edit or a reaction on a message the product does not know,
/// or in a room that takes no such action, is refused at once. No Worker in
/// time sends nothing, so it counts nothing and waits for a Worker. A Worker
/// that runs but does not register the room in time sent nothing either, but
/// counts, so a product that no longer registers the room does not hold its
/// outbox for good.
///
/// Every other outcome leaves it open whether the product has the action. A
/// new message goes again under its id, which the product answers as the
/// first time, until [`CHAT_OUTBOX_REFUSAL_LIMIT`] such sends in a row. An
/// edit or a reaction carries no id, so the product cannot tell a repeat
/// from a new change: it goes again only after an answer that proves the
/// product did not apply it (`Denied`, `Unsupported`, or no such room in a
/// room the host stores), and otherwise stops at once.
pub fn chat_outbox_step(
	action: &ChatUserAction,
	storage: ChatRoomStorage,
	refusals: u32,
	attempt: ChatOutboxAttempt,
) -> ChatOutboxStep {
	let new_message = matches!(action, ChatUserAction::NewMessage { .. });
	let open = |reason| {
		let refusals = refusals.saturating_add(1);
		if refusals < CHAT_OUTBOX_REFUSAL_LIMIT {
			ChatOutboxStep::Retry { reason, refusals, after: ChatOutboxWait::Delay }
		} else if new_message {
			ChatOutboxStep::GaveUp { reason }
		} else {
			ChatOutboxStep::Refused { reason, product_reason: None }
		}
	};
	let unknown = |reason| {
		if new_message { open(reason) } else { ChatOutboxStep::GaveUp { reason } }
	};
	let refused = |reason| ChatOutboxStep::Refused { reason, product_reason: None };
	let answer = match attempt {
		ChatOutboxAttempt::Answered(answer) => *answer,
		ChatOutboxAttempt::NoWorker => {
			return ChatOutboxStep::Retry {
				reason: "no Worker of the product took the room in time",
				refusals,
				after: ChatOutboxWait::Worker,
			};
		},
		ChatOutboxAttempt::NotRegistered => {
			return open("the Worker of the product did not register the room in time");
		},
		ChatOutboxAttempt::NoAnswer => return unknown("the product did not answer in time"),
	};
	match answer {
		Ok(ProductChatUserActionResponse::Acknowledged) => ChatOutboxStep::Taken { created: None },
		Ok(ProductChatUserActionResponse::MessageCreated(message)) => match storage {
			ChatRoomStorage::Product if new_message => {
				ChatOutboxStep::Taken { created: Some(Box::new(message)) }
			},
			ChatRoomStorage::Host if new_message => {
				refused("the product created a message in a room the host stores")
			},
			ChatRoomStorage::Host | ChatRoomStorage::Product => {
				ChatOutboxStep::Taken { created: None }
			},
		},
		Err(CallError::Domain(ProductChatUserActionError::Rejected { reason })) => {
			ChatOutboxStep::Refused {
				reason: "the product rejected the action",
				product_reason: ProductReason::new(&reason),
			}
		},
		Err(CallError::Domain(ProductChatUserActionError::UnknownRoom)) => match storage {
			ChatRoomStorage::Product => ChatOutboxStep::Dropped,
			ChatRoomStorage::Host => open("the product knows no such room"),
		},
		Err(CallError::Domain(ProductChatUserActionError::UnknownMessage)) if new_message => {
			open("the product knows no such message")
		},
		Err(CallError::Domain(ProductChatUserActionError::UnknownMessage)) => {
			refused("the product knows no such message")
		},
		Err(CallError::Domain(ProductChatUserActionError::NotAvailable)) if new_message => {
			open("the product takes no such action here")
		},
		Err(CallError::Domain(ProductChatUserActionError::NotAvailable)) => {
			refused("the product takes no such action here")
		},
		Err(CallError::Denied) => open("the product denied the action"),
		Err(CallError::Unsupported) => open("the product takes no user action"),
		Err(CallError::MalformedFrame { .. }) => unknown("the answer did not decode"),
		Err(CallError::HostFailure { .. }) => unknown("the call failed before an answer"),
		Err(CallError::Cancelled) => unknown("the request was cancelled"),
	}
}

/// The position in `entries`, oldest first, of the entry whose action goes
/// next: the oldest one that has an action. A failed entry does not hold back
/// the ones after it.
pub fn chat_outbox_next(entries: &[ChatOutboxEntry]) -> Option<usize> {
	entries.iter().position(|entry| entry.next_action().is_some())
}

/// How the next action of an entry bound as `bound` reaches the product,
/// given `facts`.
///
/// An entry goes only while the room is bound as it was when the user acted;
/// otherwise it is stale. A room the product keeps takes every action. A room
/// the host stores takes them once it is registered for user actions, and only
/// for a message the host store still holds.
pub fn chat_outbox_route(bound: ChatOutboxBinding, facts: ChatOutboxFacts) -> ChatOutboxRoute {
	if bound != facts.room {
		return ChatOutboxRoute::Stale;
	}
	match bound.storage {
		ChatRoomStorage::Product => ChatOutboxRoute::Send,
		ChatRoomStorage::Host if !facts.stored => ChatOutboxRoute::Drop,
		ChatRoomStorage::Host if facts.registered => ChatOutboxRoute::Send,
		ChatRoomStorage::Host => ChatOutboxRoute::AwaitRegistration,
	}
}

/// How long a room waits before it sends again after `retries` sends in a row
/// that did not settle: two seconds after the first, doubling, at most a
/// minute.
pub fn chat_outbox_retry_delay(retries: u32) -> Duration {
	let doublings = retries.saturating_sub(1);
	let factor = 1_u32.checked_shl(doublings).unwrap_or(u32::MAX);
	FIRST_RETRY_DELAY.saturating_mul(factor).min(LONGEST_RETRY_DELAY)
}

/// The messages a view of a room the product keeps shows: `window`, oldest
/// first as the product gave it, with the outbox of the room.
///
/// A message the window holds shows the changes of the user that wait for it.
/// An entry whose message the window does not hold yet shows as the user's
/// message at the time the user sent it, after the window's messages of that
/// time or earlier, with its [`ChatOutboxStatus`]. An entry never shows twice:
/// once the window holds its id, the product's copy takes its place. Only a
/// window that `reaches_newest`, the newest message of the room, shows such
/// entries, so a waiting message never shows among older pages.
pub fn chat_outbox_view(
	window: Vec<ChatMessage>,
	entries: &[ChatOutboxEntry],
	reaches_newest: bool,
) -> Vec<ChatOutboxShown> {
	let mut shown: Vec<ChatOutboxShown> = window
		.into_iter()
		.map(|message| ChatOutboxShown { message, outbox: None })
		.collect();
	for entry in entries {
		match shown.iter_mut().find(|shown| shown.message.message_id == entry.message_id) {
			Some(held) if held.message.origin.participant_id == USER_PARTICIPANT_ID => {
				entry.show_changes(&mut held.message);
			},
			None if reaches_newest => {
				let message = entry.pending_message();
				let at = shown
					.iter()
					.rposition(|held| held.message.timestamp <= message.timestamp)
					.map_or(0, |index| index + 1);
				shown.insert(at, ChatOutboxShown { message, outbox: entry.status() });
			},
			Some(_) | None => {},
		}
	}
	shown
}

/// Set whether the user reacted with `emoji` among `reactions`, keeping the
/// reactions of the others.
fn set_user_reaction(reactions: &mut Vec<ChatReactionSummary>, emoji: &str, reacted: bool) {
	let Some(index) = reactions.iter().position(|summary| summary.emoji == emoji) else {
		if reacted {
			reactions.push(ChatReactionSummary {
				emoji: emoji.to_owned(),
				count: 1,
				reacted_by_user: true,
				unseen: false,
			});
		}
		return;
	};
	let summary = &mut reactions[index];
	if summary.reacted_by_user == reacted {
		return;
	}
	summary.reacted_by_user = reacted;
	summary.count =
		if reacted { summary.count.saturating_add(1) } else { summary.count.saturating_sub(1) };
	if summary.count == 0 {
		reactions.remove(index);
	}
}

#[cfg(test)]
mod tests;
