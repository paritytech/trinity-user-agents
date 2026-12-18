//! The chat database's schema migrations, independent of the core database.

mod v00_to_v01_chat_rooms;
mod v01_to_v02_user_actions;
mod v02_to_v03_outbox;

use rusqlite_migration::Migrations;

/// Schema version of the chat database.
///
/// This is the number of migrations in `chat_migrations`. Read-only
/// snapshots require this version and never apply migrations.
pub const CHAT_SCHEMA_VERSION: u32 = 3;

/// Returns the chat migrations in application order.
///
/// Append one migration per change. A released migration never changes.
pub fn chat_migrations() -> Migrations<'static> {
	Migrations::new(vec![
		v00_to_v01_chat_rooms::create_chat_rooms(),
		v01_to_v02_user_actions::add_user_actions(),
		v02_to_v03_outbox::add_outbox(),
	])
}
