//! What the chat list shows for a product room, and the order of its rows.

use core::cmp::{Ordering, Reverse};

use crate::latest::{
	ChatPreviewMessage, ChatPreviewReaction, ChatRoomActivity, ChatRoomBadge, ImageSource,
};
use parity_scale_codec::{Decode, Encode};

use super::declarations::{self, ChatDeclarationsLayout};

/// What a host reads to draw the chat list row of a product room.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatListRowFacts {
	/// The stored configuration bytes of the room, if any.
	pub stored_config: Option<Vec<u8>>,
	/// The stored preview bytes of the room, if any.
	pub stored_preview: Option<Vec<u8>>,
	/// The layout of `stored_preview`.
	pub layout: ChatDeclarationsLayout,
	/// The number of unread messages the host counts in the room.
	pub host_unread_count: u32,
	/// The host holds a reaction of the contact that the user did not see.
	pub host_unseen_reaction: bool,
}

/// What the chat list shows for a product room.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatListRow {
	/// The room goes with the pinned rooms, above the others.
	pub pinned: bool,
	/// The time the room sorts by, in milliseconds since the Unix epoch, when
	/// the product gives it. `None` sorts the room by its newest stored
	/// message. See [`ChatListOrderKey::product_time`].
	pub product_time: Option<u64>,
	/// The badge on the row.
	pub badge: ChatListBadge,
	/// What the room adds to the unread total of the app. `None`: the host
	/// counts the unread messages of the room as it does for any chat.
	pub declared_unread: Option<u32>,
	/// The line under the name of the room.
	pub line: ChatListLine,
	/// The row shows that the contact reacted and the user did not see it.
	pub unseen_reaction: bool,
}

/// The badge on a chat list row.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatListBadge {
	/// No badge.
	None,
	/// A number above zero.
	Count {
		/// The number.
		count: u32,
	},
	/// An image in place of the number.
	Image {
		/// The image.
		icon: ImageSource,
	},
}

/// The line under the name of a room in the chat list.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ChatListLine {
	/// The preview line of the newest message the host holds, or nothing
	/// when it holds none.
	HostLastMessage,
	/// The preview line of this message.
	Message(ChatPreviewMessage),
	/// The reaction, newer than the newest message.
	Reaction(ChatPreviewReaction),
	/// This line, for example "Ben is typing".
	Activity(ChatRoomActivity),
}

/// The chat list row of a product room.
///
/// - The row is pinned when the preview says so.
/// - The badge: a declared count replaces the host count, and zero shows no badge; a declared image
///   replaces the count and adds nothing to the unread total of the app; no declared badge keeps
///   the host count.
/// - The line: an activity, else a reaction newer than the newest message, else the declared newest
///   message, else the host's newest message.
/// - The product gives the sort time with the preview `timestamp`. When it gives none, a room whose
///   product stores the messages sorts by the time of the declared newest message, and any other
///   room by its newest stored message.
/// - The unseen reaction: in a room whose product stores the messages, the preview alone says it;
///   in any other room, the preview or the host.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn chat_list_row(facts: ChatListRowFacts) -> ChatListRow {
	let product_source = facts
		.stored_config
		.and_then(declarations::decode_chat_room_config)
		.unwrap_or_default()
		.product_source;
	let Some(preview) = facts
		.stored_preview
		.and_then(|bytes| declarations::decode_chat_room_preview(bytes, facts.layout))
	else {
		return ChatListRow {
			pinned: false,
			product_time: None,
			badge: count_badge(facts.host_unread_count),
			declared_unread: None,
			line: ChatListLine::HostLastMessage,
			unseen_reaction: facts.host_unseen_reaction && !product_source,
		};
	};
	let (badge, declared_unread) = match preview.badge {
		None => (count_badge(facts.host_unread_count), None),
		Some(ChatRoomBadge::UnreadCount { count }) => (count_badge(count), Some(count)),
		Some(ChatRoomBadge::Image { icon }) => (ChatListBadge::Image { icon }, Some(0)),
	};
	let declared_unseen = preview.unseen_reactions > 0;
	let product_time = preview.timestamp.or_else(|| {
		product_source.then(|| preview.last_message.as_ref().map(|message| message.timestamp))?
	});
	let line = match (preview.activity, preview.last_reaction, preview.last_message) {
		(Some(activity), _, _) => ChatListLine::Activity(activity),
		(None, Some(reaction), _) => ChatListLine::Reaction(reaction),
		(None, None, Some(message)) => ChatListLine::Message(message),
		(None, None, None) => ChatListLine::HostLastMessage,
	};
	ChatListRow {
		pinned: preview.pinned,
		product_time,
		badge,
		declared_unread,
		line,
		unseen_reaction: declared_unseen || (facts.host_unseen_reaction && !product_source),
	}
}

fn count_badge(count: u32) -> ChatListBadge {
	if count == 0 { ChatListBadge::None } else { ChatListBadge::Count { count } }
}

/// What orders one row of the chat list. Any chat can have a row, also a
/// chat that is not a product room.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ChatListOrderKey {
	/// The row goes with the pinned rows.
	pub pinned: bool,
	/// The time a product gives the room, from [`ChatListRow::product_time`].
	/// A row with it sorts by it; a row without it sorts by its newest
	/// stored message.
	pub product_time: Option<u64>,
	/// The local order of the newest stored message of the chat, which the
	/// host keeps. `None` when the chat holds no message.
	pub message_order: Option<i64>,
	/// The time of the newest stored message, in milliseconds since the Unix
	/// epoch.
	pub message_time: Option<u64>,
	/// Orders two rows that are otherwise equal, by its bytes. A host passes
	/// a stable id of the chat.
	pub tie_break: String,
}

/// The order of the chat list, as indices into `keys`.
///
/// The pinned rows come first, then the others. In each part the rows go
/// newest first. The rows that sort by a stored message keep the order of the
/// host: by the local order of the message, then by its time. A row with a
/// product time goes before the first of those rows whose newest message is
/// not newer than that time. Equal rows go by `tie_break`.
///
/// # Panics
///
/// If `keys` holds more than `u32::MAX` rows, whose indices the answer cannot
/// carry.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn chat_list_order(keys: Vec<ChatListOrderKey>) -> Vec<u32> {
	let indices: Vec<usize> = (0..keys.len()).collect();
	let (pinned, others): (Vec<usize>, Vec<usize>) =
		indices.into_iter().partition(|&index| keys[index].pinned);
	let ordered: Vec<usize> =
		by_recency(&keys, pinned).into_iter().chain(by_recency(&keys, others)).collect();
	ordered
		.into_iter()
		.map(|index| u32::try_from(index).expect("a chat list has fewer than 2^32 rows"))
		.collect()
}

fn by_recency(keys: &[ChatListOrderKey], rows: Vec<usize>) -> Vec<usize> {
	let (mut by_product, mut by_message): (Vec<usize>, Vec<usize>) =
		rows.into_iter().partition(|&index| keys[index].product_time.is_some());
	by_message.sort_by(|&left, &right| {
		let (left, right) = (&keys[left], &keys[right]);
		Reverse(left.message_order.is_some())
			.cmp(&Reverse(right.message_order.is_some()))
			.then(right.message_order.cmp(&left.message_order))
			.then(right.message_time.cmp(&left.message_time))
			.then_with(|| left.tie_break.cmp(&right.tie_break))
	});
	by_product.sort_by(|&left, &right| {
		let (left, right) = (&keys[left], &keys[right]);
		right
			.product_time
			.cmp(&left.product_time)
			.then_with(|| left.tie_break.cmp(&right.tie_break))
	});

	let mut ordered = Vec::with_capacity(by_message.len() + by_product.len());
	let mut messages = by_message.into_iter().peekable();
	for product_row in by_product {
		let time = keys[product_row].product_time;
		while let Some(&message_row) = messages.peek() {
			if !has_message_newer_than(&keys[message_row], time) {
				break;
			}
			ordered.push(message_row);
			messages.next();
		}
		ordered.push(product_row);
	}
	ordered.extend(messages);
	ordered
}

fn has_message_newer_than(key: &ChatListOrderKey, time: Option<u64>) -> bool {
	key.message_order.is_some() && key.message_time.cmp(&time) == Ordering::Greater
}

#[cfg(test)]
mod tests;
