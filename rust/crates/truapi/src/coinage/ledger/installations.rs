//! The other installations of the seed, which recovery scans.

use rusqlite::{Connection, Transaction, named_params};

use crate::{
	coinage::queries::rows,
	installation::{InstallationId, stored_installation_id},
	store::DbError,
};

/// Another installation of this seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnownInstallation {
	/// Its id.
	pub id: InstallationId,
	/// Whether its first scan has completed.
	pub first_scan_done: bool,
}

/// Every other installation of this seed that recovery knows.
pub fn known_installations(conn: &Connection) -> Result<Vec<KnownInstallation>, DbError> {
	let query = r#"
		SELECT id, first_scan_done
		FROM coinage_installation
		ORDER BY id
	"#;
	rows(conn, query, |row| {
		Ok(KnownInstallation { id: InstallationId(row.get(0)?), first_scan_done: row.get(1)? })
	})
}

/// Records the installations that the registry lists. A known installation is never
/// removed and keeps its scan progress.
///
/// The current installation is left out. The ledger knows its assets, so there is nothing to
/// recover.
pub fn add_installations(tx: &Transaction<'_>, listed: &[InstallationId]) -> Result<(), DbError> {
	let current = stored_installation_id(tx)?;
	for id in listed.iter().filter(|id| Some(**id) != current) {
		tx.execute(
			r#"
				INSERT INTO coinage_installation (id)
				VALUES (:id)
				ON CONFLICT (id) DO NOTHING
			"#,
			named_params! { ":id": id.0 },
		)?;
	}
	Ok(())
}
