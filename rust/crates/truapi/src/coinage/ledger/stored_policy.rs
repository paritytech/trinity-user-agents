//! The user's privacy policy as the ledger stores it.

use rusqlite::{Connection, Transaction};

use super::settings::{read_setting, write_setting};
use crate::{coinage::PrivacyPolicy, store::DbError};

/// The setting that holds the policy.
const POLICY: &str = "policy";

/// Replaces the stored policy. Nothing else stored changes with it, because
/// what depends on the policy is computed when it is read.
pub fn set_policy(tx: &Transaction<'_>, policy: &PrivacyPolicy) -> Result<(), DbError> {
	write_setting(tx, POLICY, policy)
}

/// The stored policy; the *Fastest* preset until the user has chosen one.
/// Fails when the stored bytes hold a setting this version does not know.
pub fn read_policy(conn: &Connection) -> Result<PrivacyPolicy, DbError> {
	let stored: Option<PrivacyPolicy> = read_setting(conn, POLICY)?;
	Ok(stored.unwrap_or_else(PrivacyPolicy::fastest))
}
