//! Schema version 24: the address prefixes the stack's chains declare.

use rusqlite_migration::M;

/// Creates `address_prefixes`, which holds the address prefix read from the
/// runtime of each of the stack's chains, by the chain's id. `genesis_hash`
/// is the chain's genesis hash when it was read, so a prefix read from a
/// chain that restarted from genesis is never taken for the chain that runs
/// now.
pub fn create_address_prefixes() -> M<'static> {
	M::up(
		"CREATE TABLE address_prefixes (
			chain_id TEXT NOT NULL PRIMARY KEY,
			genesis_hash BLOB NOT NULL,
			prefix INTEGER NOT NULL
		);",
	)
}
