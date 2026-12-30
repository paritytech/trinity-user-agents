//! Schema version 26: the hosts paired with a wallet.

use rusqlite_migration::M;

/// Creates `paired_host`, one row for each host paired with a wallet.
///
/// `wallet` is the wallet's root public key, so the hosts of another wallet
/// are neither listed nor served. A pairing id is never reused, even if the
/// same keys pair again. Late sync acknowledgements can only advance the
/// pairing that sent the updates.
pub fn create_paired_hosts() -> M<'static> {
	M::up(
		r#"
		CREATE TABLE paired_host (
			pairing_id INTEGER PRIMARY KEY AUTOINCREMENT,
			wallet BLOB NOT NULL,
			statement_account_id BLOB NOT NULL,
			encryption_public_key BLOB NOT NULL,
			host_name TEXT,
			host_version TEXT,
			platform_type TEXT,
			platform_version TEXT,
			stack TEXT,
			paired_at INTEGER NOT NULL,
			outgoing_update_time INTEGER,
			last_sync_offer_id TEXT,
			UNIQUE (wallet, statement_account_id)
		);
		"#,
	)
}
