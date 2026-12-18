//! Schema version 25: what the core reads from the stack's chains.

use rusqlite_migration::M;

/// Creates `chain_properties`, which holds each value the core last read
/// from one of the stack's chains, by the chain's id and the value's
/// property name, SCALE-encoded. `cache_key` is the chain's
/// `HostChain::cache_key` when it was read, so a value read from a chain that
/// restarted from genesis, or from an earlier generation or another stack, is
/// never taken for the chain that runs now.
pub fn create_chain_properties() -> M<'static> {
	M::up(
		r#"
		CREATE TABLE chain_properties (
			chain_id TEXT NOT NULL,
			property TEXT NOT NULL,
			cache_key TEXT NOT NULL,
			value BLOB NOT NULL,
			PRIMARY KEY (chain_id, property)
		);
		"#,
	)
}
