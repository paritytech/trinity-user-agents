//! The rules of the product rooms of Chat Extension v2 that a host stores.
//!
//! The host keeps the rooms in its own database. These functions decide what
//! a change does, so every host applies the same rules. They are pure: a host
//! opens its write transaction, reads the facts the function asks for, calls
//! it, writes the answer and commits. Nothing here calls back into the host,
//! keeps state or blocks, so a host can call it inside a transaction.
//!
//! - [`chat_feed_read`] and [`decide_chat_feed_from_snapshot`] decide one `ChatFeedUpdate` from
//!   a snapshot of its room. The core runs them; a store reads the snapshot and writes the answer
//!   only if the room still reads as that snapshot.
//! - [`decide_chat_room_config`] and [`decide_chat_room_delete`] answer `create_room` and
//!   `delete_room`.
//! - [`encode_chat_room_config`], [`decode_chat_room_config`], [`encode_chat_room_preview`] and
//!   [`decode_chat_room_preview`] make the bytes a host stores for the declarations of a room.
//! - [`chat_room_policy`], [`chat_room_placeholder`], [`chat_list_row`] and [`chat_list_order`]
//!   give what a room and the chat list show.
//! - [`answer_chat_room_rule_call`] runs the room decisions from SCALE bytes, for a host that
//!   reaches the core through bytes.
//!
//! The fact and decision types are host-internal: no product sees them.

mod call;
mod declarations;
mod feed;
mod feed_storage;
mod list;
mod message_id;
mod room;
#[cfg(test)]
mod test_fixtures;

pub use call::answer_chat_room_rule_call;
pub use declarations::*;
pub use feed::{ChatFeedDecision, ChatFeedWrite, ChatMessageAuthor, ChatStoredMessage};
pub use feed_storage::*;
pub use list::*;
pub use message_id::*;
pub use room::*;

#[cfg(test)]
mod tests;
