//! The earlier installations of the seed, and how far each was scanned.

use std::collections::BTreeMap;

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use crate::{
	coinage::{
		PurseId,
		queries::{decode, rows},
	},
	gap_scan::ScanPosition,
	installation::{InstallationId, stored_installation_id},
	store::DbError,
};

/// How far one earlier installation has been scanned (F4).
#[derive(Clone, Debug, Default, PartialEq, Eq, Encode, Decode)]
pub struct ScanProgress {
	/// Whether its first scan has completed.
	pub first_scan_done: bool,
	/// Where the next scan of each purse goes on.
	pub positions: BTreeMap<PurseId, ScanPosition>,
}

/// Every earlier installation, in the order they were learned, with its scan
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

/// Records the installations that the registry lists. A known installation is never
/// removed and keeps its progress (invariant 4).
///
/// The current installation is left out. The ledger knows its assets, and a scan
/// of it would keep the recovery open.
pub fn add_installations(tx: &Transaction<'_>, listed: &[InstallationId]) -> Result<(), DbError> {
	let current = stored_installation_id(tx)?;
	for id in listed.iter().filter(|id| Some(**id) != current) {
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

/// Where the next scan of `purse` under `installation` goes on. None when no scan
/// read any of its keys.
pub fn read_scan_position(
	conn: &Connection,
	installation: InstallationId,
	purse: PurseId,
) -> Result<Option<ScanPosition>, DbError> {
	let progress = read_progress(conn, installation)?;
	Ok(progress.and_then(|progress| progress.positions.get(&purse).copied()))
}

/// Stores where the next scan of `purse` under `installation` goes on. Does nothing
/// for an installation that is not known.
pub fn save_scan_position(
	tx: &Transaction<'_>,
	installation: InstallationId,
	purse: PurseId,
	position: ScanPosition,
) -> Result<(), DbError> {
	let Some(mut progress) = read_progress(tx, installation)? else { return Ok(()) };
	progress.positions.insert(purse, position);
	write_progress(tx, installation, &progress)
}

/// Records that the first scan of `installation` has completed. Does nothing for an
/// installation that is not known.
pub fn mark_first_scan_done(
	tx: &Transaction<'_>,
	installation: InstallationId,
) -> Result<(), DbError> {
	let Some(progress) = read_progress(tx, installation)? else { return Ok(()) };
	write_progress(tx, installation, &ScanProgress { first_scan_done: true, ..progress })
}

fn read_progress(
	conn: &Connection,
	installation: InstallationId,
) -> Result<Option<ScanProgress>, DbError> {
	let progress = conn
		.query_row(
			r#"
				SELECT progress
				FROM coinage_installation
				WHERE id = :id
			"#,
			named_params! { ":id": installation.encode() },
			|row| decode(row, 0),
		)
		.optional()?;
	Ok(progress)
}

fn write_progress(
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
