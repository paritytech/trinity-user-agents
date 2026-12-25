//! Schema version 25: the coinage layer's operations (B4).

use rusqlite_migration::M;

/// Creates `coinage_operation`: each operation's identity, kind and
/// arguments, a requested cancellation, an export's release and the coins it
/// hands to its payee, the stored wait and the deadline of an operation that runs
/// in steps, and the stored end of any operation.
pub fn create_coinage_operations() -> M<'static> {
	M::up(
		r#"
		CREATE TABLE coinage_operation (
			scope BLOB NOT NULL,
			id BLOB NOT NULL,
			kind BLOB NOT NULL,
			arguments BLOB NOT NULL,
			cancel_requested INTEGER NOT NULL DEFAULT 0,
			released INTEGER NOT NULL DEFAULT 0,
			step_wait BLOB,
			deadline INTEGER,
			ended BLOB,
			exported BLOB,
			PRIMARY KEY (scope, id)
		) STRICT;
		"#,
	)
}
