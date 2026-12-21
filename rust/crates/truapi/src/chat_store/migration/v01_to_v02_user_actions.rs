//! Schema version 2: rooms registered for user actions, and quotes of messages
//! the room does not hold yet.

use rusqlite_migration::M;

/// Adds the user-action registration of a room and the product id of a quoted
/// message that has not arrived yet.
///
/// `user_actions` holds the id of the store ownership that registered the
/// room, 0 for none. A registration ends with the next `create_room` of the
/// room, and with the ownership that made it. A message that
/// quotes a message the room does not hold keeps the product id of the quote
/// until that message arrives.
pub fn add_user_actions() -> M<'static> {
	M::up(USER_ACTIONS)
}

const USER_ACTIONS: &str = r#"
ALTER TABLE chat_rooms ADD COLUMN user_actions INTEGER NOT NULL DEFAULT 0;
ALTER TABLE chat_messages ADD COLUMN reply_to_pending TEXT;
CREATE INDEX chat_messages_reply_to_pending
	ON chat_messages (chat_key, reply_to_pending)
	WHERE reply_to_pending IS NOT NULL;
"#;
