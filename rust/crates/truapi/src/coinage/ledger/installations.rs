//! The installations of the seed that recovery scans.

use rusqlite::{Connection, Transaction, named_params};

use crate::{coinage::queries::rows, installation::InstallationId, store::DbError};

/// An installation of this seed that recovery scans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnownInstallation {
	/// Its id.
	pub id: InstallationId,
	/// Whether its first scan has completed.
	pub first_scan_done: bool,
}

/// Every installation of this seed that recovery scans, with its scan progress.
/// It can contain the current one.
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

/// Records installations that recovery found. A known installation is never
/// removed and keeps its scan progress.
pub fn add_installations(tx: &Transaction<'_>, ids: &[InstallationId]) -> Result<(), DbError> {
	for id in ids {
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

/// Records that the first scan of `installation` has completed. Does nothing for
/// an installation that is not known.
pub fn mark_first_scan_done(
	tx: &Transaction<'_>,
	installation: InstallationId,
) -> Result<(), DbError> {
	tx.execute(
		r#"
			UPDATE coinage_installation
			SET first_scan_done = 1
			WHERE id = :id
		"#,
		named_params! { ":id": installation.0 },
	)?;
	Ok(())
}
