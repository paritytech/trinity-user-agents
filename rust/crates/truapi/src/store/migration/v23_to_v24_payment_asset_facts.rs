//! Schema version 24: what the chain that issues the stack's payment asset says
//! of it.

use rusqlite_migration::M;

/// Creates `payment_asset_facts`, which holds the facts last read for the
/// payment asset of the stack the host runs. `read_for` names the asset and
/// the chain they were read from, so facts read from a chain that restarted
/// are never taken for the chain that runs now.
pub fn create_payment_asset_facts() -> M<'static> {
	M::up(
		r#"
		CREATE TABLE payment_asset_facts (
			read_for TEXT NOT NULL PRIMARY KEY,
			pallet_index INTEGER NOT NULL,
			symbol TEXT NOT NULL,
			decimals INTEGER NOT NULL
		);
		"#,
	)
}
