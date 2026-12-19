//! Registration of a room for chat user actions.
//!
//! The variant order of each enum here is part of the wire. Add a new variant
//! after the last one, and never reorder or remove a variant.

use parity_scale_codec::{Decode, Encode};

/// Request to receive the user actions of a room.
///
/// After it, the host sends what the user does in the room as
/// `user_action`, and stops sending a message of the user as a
/// `MessagePosted` action. A `create_room` for the room ends the
/// registration, so a product registers again each time it declares the
/// room.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HostChatRegisterUserActionsRequest {
	/// A room that this product created.
	pub room_id: String,
}

/// Failure to register for the user actions of a room.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum HostChatRegisterUserActionsError {
	/// This product created no room with this id.
	UnknownRoom,
	/// The product takes part in the room as a bot, not as its host.
	NotRoomHost,
}
