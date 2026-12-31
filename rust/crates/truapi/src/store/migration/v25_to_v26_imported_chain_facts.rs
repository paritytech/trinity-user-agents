//! Schema version 26: what an imported stack's chains said of themselves.

use rusqlite_migration::M;

/// Creates `imported_chain_facts`, which holds what the chains of an imported
/// stack said of themselves when it was imported, by the stack's id. `facts` is
/// the JSON a host build ships for its own stack.
pub fn create_imported_chain_facts() -> M<'static> {
	M::up(
		r#"
		CREATE TABLE imported_chain_facts (
			stack_id TEXT NOT NULL PRIMARY KEY,
			facts TEXT NOT NULL
		);
		"#,
	)
}
