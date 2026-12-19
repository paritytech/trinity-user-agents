//! The rules of the product rooms of Chat Extension v2 that a host stores.
//!
//! The host keeps the rooms in its own database. These functions decide what
//! a change does, so every host applies the same rules. They are pure: a host
//! opens its write transaction, reads the facts the function asks for, calls
//! it, writes the answer and commits. Nothing here calls back into the host,
//! keeps state or blocks, so a host can call it inside a transaction.
//!
//! - [`chat_room_config_decision`] answers `create_room`.
//! - [`decode_chat_room_config`], [`encode_chat_room_preview`] and [`decode_chat_room_preview`]
//!   make and read the bytes a host stores for the declarations of a room.
//! - [`chat_list_row`] and [`chat_list_order`] give what the chat list shows.
//! - [`chat_stored_message_id`] and [`chat_product_message_id`] map the id of a pushed message.
//! - [`prepare_chat_feed_update`] and [`chat_feed_decision`] apply one `ChatFeedUpdate` inside the
//!   store's write transaction.
//! - [`chat_user_action_verdict`] reads the answer of a product to a user action, and
//!   [`chat_status_advances`] keeps the status of a message of the user moving forward;
//!   [`chat_product_room_action_verdict`] reads it for a room the product stores.
//! - [`ChatOutboxEntry`], [`chat_outbox_step`], [`chat_outbox_next`], [`chat_outbox_route`] and
//!   [`chat_outbox_view`] keep the messages the user sent until the product has them, whoever
//!   stores the room.
//!
//! The fact and decision types are host-internal: no product sees them.

mod declarations;
mod feed;
mod list;
mod message_id;
mod outbox;
mod room;
mod user_actions;

pub use declarations::{
	decode_chat_room_config, decode_chat_room_preview, encode_chat_room_preview,
};
pub use feed::*;
pub use list::*;
pub use message_id::*;
pub use outbox::*;
pub use room::*;
pub use user_actions::*;
