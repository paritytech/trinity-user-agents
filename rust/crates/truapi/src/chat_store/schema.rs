//! Schema of the dedicated chat SQLite file.
//!
//! The chat file has its own migrations, independent of the core database.
//! Product rooms are explicit rows keyed by `(product_id, room_id)`: a
//! `ChatExtension:` prefix in a chat id is not enough to make a product room.

use rusqlite_migration::{M, Migrations};

/// Version of the chat schema that the core creates and checks.
pub const CHAT_SCHEMA_VERSION: u32 = 3;

/// The chat database's migrations, applied by the app-owned opener.
pub fn chat_migrations() -> Migrations<'static> {
	Migrations::new(vec![
		M::up(INITIAL_SCHEMA),
		M::up(LEGACY_ROOM_OWNERSHIP),
		M::up(LEGACY_ROOM_RETRYABLE),
	])
}

const INITIAL_SCHEMA: &str = "
CREATE TABLE chat_meta (
	id INTEGER PRIMARY KEY CHECK (id = 1),
	commit_revision INTEGER NOT NULL,
	next_order INTEGER NOT NULL
);
INSERT INTO chat_meta (id, commit_revision, next_order) VALUES (1, 0, 0);

CREATE TABLE chat_rooms (
	product_id TEXT NOT NULL,
	room_id TEXT NOT NULL,
	chat_key TEXT NOT NULL UNIQUE,
	name TEXT NOT NULL,
	icon BLOB,
	description TEXT,
	placeholder TEXT,
	footer BLOB,
	config BLOB,
	config_generation INTEGER NOT NULL DEFAULT 0,
	preview BLOB,
	badge_kind INTEGER NOT NULL DEFAULT 0,
	badge_count INTEGER NOT NULL DEFAULT 0,
	created_at INTEGER NOT NULL,
	updated_at INTEGER NOT NULL,
	PRIMARY KEY (product_id, room_id)
);

CREATE TABLE chat_bots (
	product_id TEXT NOT NULL,
	bot_id TEXT NOT NULL,
	name TEXT NOT NULL,
	icon TEXT NOT NULL,
	created_at INTEGER NOT NULL,
	PRIMARY KEY (product_id, bot_id)
);

CREATE TABLE chat_messages (
	stored_id TEXT PRIMARY KEY,
	chat_key TEXT NOT NULL REFERENCES chat_rooms(chat_key) ON DELETE CASCADE,
	room_id TEXT NOT NULL,
	author INTEGER NOT NULL,
	origin_participant_id TEXT NOT NULL,
	timestamp INTEGER NOT NULL,
	body BLOB NOT NULL,
	body_kind INTEGER NOT NULL,
	searchable_content TEXT NOT NULL,
	status INTEGER NOT NULL,
	reply_to TEXT,
	edited_at INTEGER,
	request INTEGER NOT NULL DEFAULT 0,
	unread INTEGER NOT NULL DEFAULT 1,
	order_seq INTEGER NOT NULL UNIQUE,
	revision_body BLOB,
	revision_edited_at INTEGER
);
CREATE INDEX chat_messages_chat_order ON chat_messages (chat_key, order_seq);
CREATE INDEX chat_messages_chat_timestamp ON chat_messages (chat_key, timestamp);

CREATE TABLE chat_imported_rooms (
	product_id TEXT NOT NULL,
	room_id TEXT NOT NULL,
	imported_at INTEGER NOT NULL,
	PRIMARY KEY (product_id, room_id)
);

CREATE TABLE chat_message_reactions (
	stored_id TEXT NOT NULL REFERENCES chat_messages(stored_id) ON DELETE CASCADE,
	participant_id TEXT NOT NULL,
	emoji TEXT NOT NULL,
	seen INTEGER NOT NULL DEFAULT 0,
	PRIMARY KEY (stored_id, participant_id, emoji)
);
CREATE INDEX chat_message_reactions_message ON chat_message_reactions (stored_id);
";

const LEGACY_ROOM_OWNERSHIP: &str = "
CREATE TABLE chat_legacy_room_blocks (
	product_id TEXT NOT NULL,
	room_id TEXT NOT NULL,
	blocked_at INTEGER NOT NULL,
	PRIMARY KEY (product_id, room_id)
);

CREATE VIEW chat_badge_contributions AS
SELECT
	r.product_id AS product_id,
	r.room_id AS room_id,
	r.badge_kind AS badge_kind,
	r.badge_count AS badge_count,
	(
		SELECT COUNT(*)
		FROM chat_messages m
		WHERE m.chat_key = r.chat_key AND m.unread = 1 AND m.author != 0 AND m.body_kind != 2
	) AS unread_messages,
	CASE r.badge_kind
		WHEN 0 THEN (
			SELECT COUNT(*)
			FROM chat_messages m
			WHERE m.chat_key = r.chat_key AND m.unread = 1 AND m.author != 0 AND m.body_kind != 2
		)
		WHEN 1 THEN r.badge_count
		ELSE 0
	END AS contribution
FROM chat_rooms r
WHERE NOT EXISTS (
	SELECT 1 FROM chat_legacy_room_blocks b
	WHERE b.product_id = r.product_id AND b.room_id = r.room_id
);

CREATE VIEW chat_legacy_room_ownership AS
SELECT product_id, room_id, 'rust' AS owner
FROM chat_imported_rooms
UNION
SELECT product_id, room_id, 'rust' AS owner
FROM chat_rooms
WHERE NOT EXISTS (
	SELECT 1 FROM chat_legacy_room_blocks b
	WHERE b.product_id = chat_rooms.product_id AND b.room_id = chat_rooms.room_id
)
UNION
SELECT product_id, room_id, 'native' AS owner
FROM chat_legacy_room_blocks b
WHERE NOT EXISTS (
	SELECT 1 FROM chat_imported_rooms i
	WHERE i.product_id = b.product_id AND i.room_id = b.room_id
) AND NOT EXISTS (
	SELECT 1 FROM chat_rooms r
	WHERE r.product_id = b.product_id AND r.room_id = b.room_id
);
";

/// Retryable legacy rooms: a transient import failure blocks the Rust copy
/// exactly like a permanent block, but a later launch may import it again.
const LEGACY_ROOM_RETRYABLE: &str = "
ALTER TABLE chat_legacy_room_blocks ADD COLUMN retryable INTEGER NOT NULL DEFAULT 0;
";
