//! Schema version 22: the native tokens the stack's chains name.

use rusqlite_migration::M;

/// Creates `native_tokens`, which holds the native token last read from the
/// spec of each of the stack's chains, by the chain's id. `genesis_hash` is
/// the chain's genesis hash when it was read, so a token read from a chain
/// that restarted from genesis is never taken for the chain that runs now.
pub fn create_native_tokens() -> M<'static> {
	M::up(
		"CREATE TABLE native_tokens (
			chain_id TEXT NOT NULL PRIMARY KEY,
			genesis_hash BLOB NOT NULL,
			symbol TEXT NOT NULL,
			decimals INTEGER NOT NULL
		);",
	)
}
