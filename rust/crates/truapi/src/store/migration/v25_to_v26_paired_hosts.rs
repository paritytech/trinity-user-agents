//! Schema version 26: the hosts paired with a wallet.

use rusqlite_migration::M;

/// Creates `paired_host`, which holds one row for each host paired with a
/// wallet. `wallet` is the wallet's root public key, so the hosts of another
/// wallet are neither listed nor served. The two peer keys are what the
/// session is established and resumed on, the text columns are what the host
/// called itself when it paired, and `paired_at` is in seconds since the Unix
/// epoch.
pub fn create_paired_hosts() -> M<'static> {
	M::up(
		r#"
		CREATE TABLE paired_host (
			wallet BLOB NOT NULL,
			statement_account_id BLOB NOT NULL,
			encryption_public_key BLOB NOT NULL,
			host_name TEXT,
			host_version TEXT,
			platform_type TEXT,
			platform_version TEXT,
			stack TEXT,
			paired_at INTEGER NOT NULL,
			PRIMARY KEY (wallet, statement_account_id)
		);
		"#,
	)
}
