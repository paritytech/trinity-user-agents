//! Schema version 25: the native tokens of the stack's chains.

use rusqlite_migration::M;

/// Creates `native_tokens`, which holds the native token the core last read
/// from each of the stack's chains, by the chain's role. `cache_key` is the
/// chain's `HostChain::cache_key` when it was read, so a token read from a
/// chain that restarted from genesis, or from an earlier generation or another
/// stack, is never taken for the chain that runs now.
pub fn create_native_tokens() -> M<'static> {
	M::up(
		r#"
		CREATE TABLE native_tokens (
			role TEXT NOT NULL PRIMARY KEY,
			cache_key TEXT NOT NULL,
			symbol TEXT NOT NULL,
			decimals INTEGER NOT NULL
		);
		"#,
	)
}
