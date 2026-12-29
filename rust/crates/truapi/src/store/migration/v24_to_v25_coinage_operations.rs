//! Schema version 25: the coinage layer's operations.

use rusqlite_migration::M;

/// Creates `coinage_operation`: each operation's identity, kind and
/// arguments, a requested cancellation, an export's release and the coins it
/// hands to its payee, the stored wait and the deadline of an operation that runs
/// in steps, and the stored end of any operation.
///
/// `arguments` is SCALE-encoded, because each kind of operation has arguments
/// of its own. `step_wait` and `exported` are SCALE-encoded too. `kind` has
/// no list of the allowed names, because SQLite can extend such a list only by
/// copying the table.
pub fn create_coinage_operations() -> M<'static> {
	M::up(
		r#"
		CREATE TABLE coinage_operation (
			scope BLOB NOT NULL,
			id BLOB NOT NULL CHECK (length(id) = 32),
			kind TEXT NOT NULL,
			arguments BLOB NOT NULL,
			cancel_requested INTEGER NOT NULL DEFAULT 0 CHECK (cancel_requested IN (0, 1)),
			released INTEGER NOT NULL DEFAULT 0 CHECK (released IN (0, 1)),
			step_wait BLOB,
			deadline INTEGER,
			ended TEXT CHECK (ended IN ('DONE', 'FAILED', 'CANCELLED')),
			exported BLOB,
			PRIMARY KEY (scope, id)
		) STRICT;
		"#,
	)
}
