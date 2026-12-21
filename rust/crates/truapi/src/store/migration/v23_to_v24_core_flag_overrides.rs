//! Schema version 24: the feature flag overrides set from a debug menu.

use rusqlite_migration::M;

/// Creates `core_flag_override`, one row per flag a debug menu set a value over.
///
/// `key` is the flag's Remote Config key and `enabled` the value read in
/// place of the Firebase one. A flag without a row has no override.
pub fn create_core_flag_overrides() -> M<'static> {
	M::up(
		"CREATE TABLE core_flag_override (
			key TEXT NOT NULL PRIMARY KEY,
			enabled INTEGER NOT NULL
		);",
	)
}
