//! Schema version 24: what the chains say of the stack's payment asset.

use rusqlite_migration::M;

/// Creates `payment_asset_facts`, which holds the facts last read for the
/// payment asset of the stack the host runs. `read_for` names the asset and
/// the chains they were read from, so facts read from a chain that restarted
/// are never taken for the chain that runs now. The booleans are 0 or 1.
pub fn create_payment_asset_facts() -> M<'static> {
	M::up(
		r#"
		CREATE TABLE payment_asset_facts (
			read_for TEXT NOT NULL PRIMARY KEY,
			pallet_index INTEGER NOT NULL,
			symbol TEXT NOT NULL,
			decimals INTEGER NOT NULL,
			sufficient_where_issued INTEGER NOT NULL,
			sufficient_where_paid INTEGER NOT NULL
		);
		"#,
	)
}
