//! Rooms whose product keeps their messages.
//!
//! The host never writes the messages of these rooms to its database. An open
//! room screen asks the product for pages through a [`ProductRoomLink`] and
//! shows them in a [`ProductRoomWindow`]; the product's feed updates change
//! the open window, or the newest page the host keeps in memory for the room
//! after its screen closes. A new `create_room` that changes the configuration
//! of the room, or deletes it, drops that page and starts the open screens
//! again. `NativeChatStore::open_product_room` is the entry point.

mod cache;
mod hub;
mod link;
mod session;
mod window;

pub use cache::*;
pub use hub::*;
pub use link::*;
pub use session::*;
pub use window::*;
