//! Schema version 24: the Remote Config overrides set from a debug menu.

use rusqlite_migration::M;

/// Creates `core_remote_config_override`, one row per overridden key.
///
/// `name` is the key's name in Remote Config and `value` the string read in
/// place of the Firebase one, as the key's type reads it. A key without a row
/// has no override.
pub fn create_core_remote_config_overrides() -> M<'static> {
	M::up(
		"CREATE TABLE core_remote_config_override (
			name TEXT NOT NULL PRIMARY KEY,
			value TEXT NOT NULL
		);",
	)
}
