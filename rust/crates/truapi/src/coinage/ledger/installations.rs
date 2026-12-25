//! The installations a reconstruction learned, and how far it scanned them.

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, Transaction, named_params};

use crate::{
	coinage::queries::{decode, rows},
	installation::InstallationId,
	store::DbError,
};

/// How far a reconstruction has scanned one installation. `resume` is F4's
/// and opaque here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Encode, Decode)]
pub struct ScanProgress {
	/// Whether its first scan has completed.
	pub first_scan_done: bool,
	/// Where the next scan resumes.
	pub resume: Vec<u8>,
}

/// Every installation a reconstruction learned, in that order, with its scan
/// progress.
pub fn learned_installations(
	conn: &Connection,
) -> Result<Vec<(InstallationId, ScanProgress)>, DbError> {
	let query = r#"
		SELECT id, progress
		FROM coinage_installation
		ORDER BY learned
	"#;
	rows(conn, query, |row| Ok((decode(row, 0)?, decode(row, 1)?)))
}

/// Records earlier installations a reconstruction learned. A known
/// installation is never removed (invariant 4).
pub fn add_installations(tx: &Transaction<'_>, ids: &[InstallationId]) -> Result<(), DbError> {
	for id in ids {
		tx.execute(
			r#"
				INSERT OR IGNORE INTO coinage_installation (id, learned, progress)
				VALUES (
					:id,
					(SELECT COALESCE(MAX(learned), 0) + 1 FROM coinage_installation),
					:progress
				)
			"#,
			named_params! { ":id": id.encode(), ":progress": ScanProgress::default().encode() },
		)?;
	}
	Ok(())
}

/// Stores F4's scan progress for an installation.
pub fn record_scan(
	tx: &Transaction<'_>,
	installation: InstallationId,
	progress: &ScanProgress,
) -> Result<(), DbError> {
	tx.execute(
		r#"
			UPDATE coinage_installation
			SET progress = :progress
			WHERE id = :id
		"#,
		named_params! { ":id": installation.encode(), ":progress": progress.encode() },
	)?;
	Ok(())
}
