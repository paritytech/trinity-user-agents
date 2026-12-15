//! The rules of the product rooms of Chat Extension v2 that a host stores.
//!
//! The host keeps the rooms in its own database. These functions decide what
//! a change does, so every host applies the same rules. They are pure: a host
//! opens its write transaction, reads the facts the function asks for, calls
//! it, writes the answer and commits. Nothing here calls back into the host,
//! keeps state or blocks, so a host can call it inside a transaction.
//!
//! - [`ChatFeedRead`], [`ChatFeedRoomSnapshot`], [`ChatFeedApply`] and their parts are what a store
//!   reads and writes when the core decides one `ChatFeedUpdate`; the store writes the answer only
//!   if the room still reads as the snapshot the core decided from.
//! - [`chat_room_config_decision`] answers `create_room`.
//! - [`decode_chat_room_config`], [`encode_chat_room_preview`] and [`decode_chat_room_preview`]
//!   make and read the bytes a host stores for the declarations of a room.
//! - [`chat_list_row`] and [`chat_list_order`] give what the chat list shows.
//! - [`chat_stored_message_id`] and [`chat_product_message_id`] map the id of a pushed message.
//! - [`answer_chat_room_rule_call`] runs the configuration decision from SCALE bytes, for a host
//!   that reaches the core through bytes.
//!
//! The fact and decision types are host-internal: no product sees them.

mod call;
mod declarations;
mod feed_storage;
mod list;
mod message_id;
mod room;
#[cfg(test)]
mod test_fixtures;

pub use call::answer_chat_room_rule_call;
pub use declarations::{
	ChatDeclarationsLayout, decode_chat_room_config, decode_chat_room_preview, encode_chat_room_preview,
};
pub use feed_storage::*;
pub use list::*;
pub use message_id::*;
pub use room::*;

#[cfg(test)]
mod tests;
