//! Schema version 3: the outbox of the messages the user sent that the product
//! does not have yet.

use rusqlite_migration::M;

/// Adds the outbox: one row for each message of the user that the product
/// does not have yet, or whose later changes it does not have yet, in the
/// order the user sent them.
///
/// A row belongs to the account that was signed in when the user sent the
/// message, by its root public key, and to the room as it was then: who
/// stored its messages (`storage`: 0 the host, 1 the product) and its
/// configuration generation. It goes with its room. It keeps no history: it
/// goes once the product has the message and every change of the user on it.
/// A row of a room the host stores names the stored message it sends, by
/// stored id and order.
pub fn add_outbox() -> M<'static> {
	M::up(OUTBOX)
}

const OUTBOX: &str = r#"
CREATE TABLE chat_outbox (
	seq INTEGER PRIMARY KEY AUTOINCREMENT,
	account BLOB NOT NULL,
	chat_key TEXT NOT NULL REFERENCES chat_rooms(chat_key) ON DELETE CASCADE,
	storage INTEGER NOT NULL,
	config_generation INTEGER NOT NULL,
	message_id TEXT NOT NULL,
	sent_at INTEGER NOT NULL,
	body BLOB NOT NULL,
	reply_to TEXT,
	edit_body BLOB,
	edited_at INTEGER,
	reactions BLOB NOT NULL,
	taken_reactions BLOB NOT NULL,
	state INTEGER NOT NULL,
	product_reason TEXT,
	refusals INTEGER NOT NULL DEFAULT 0,
	stored_id TEXT,
	stored_order INTEGER,
	previous_revision BLOB,
	in_flight BLOB,
	UNIQUE (chat_key, message_id)
);
CREATE INDEX chat_outbox_stored ON chat_outbox (stored_id) WHERE stored_id IS NOT NULL;
"#;
