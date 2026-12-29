//! How far recovery has scanned the purses of each other installation.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, named_params};

use crate::{
	coinage::PurseId,
	gap_scan::{IndexSpaceProgress, ScanPosition},
	installation::InstallationId,
	store::DbError,
};

/// How far `purse` was scanned under `installation`.
pub fn read_scan_progress(
	conn: &Connection,
	installation: InstallationId,
	purse: PurseId,
) -> Result<IndexSpaceProgress, DbError> {
	let progress = conn
		.query_row(
			r#"
				SELECT next_index, empty_run, held_anything, finished_scans_end
				FROM coinage_scan_position
				WHERE installation = :installation
					AND purse = :purse
			"#,
			named_params! { ":installation": installation.0, ":purse": purse.0 },
			index_space_progress,
		)
		.optional()?;
	Ok(progress.unwrap_or_default())
}

fn index_space_progress(row: &Row<'_>) -> rusqlite::Result<IndexSpaceProgress> {
	let position = ScanPosition {
		next_index: row.get("next_index")?,
		empty_run: row.get("empty_run")?,
		held_anything: row.get("held_anything")?,
	};
	Ok(IndexSpaceProgress { position, finished_scans_end: row.get("finished_scans_end")? })
}

/// Stores that the scan of `purse` under `installation` has come to `position`.
pub fn save_scan_position(
	tx: &Transaction<'_>,
	installation: InstallationId,
	purse: PurseId,
	position: ScanPosition,
) -> Result<(), DbError> {
	tx.execute(
		r#"
			INSERT INTO coinage_scan_position
				(installation, purse, next_index, empty_run, held_anything)
			VALUES (:installation, :purse, :next_index, :empty_run, :held_anything)
			ON CONFLICT (installation, purse) DO UPDATE
			SET next_index = excluded.next_index,
				empty_run = excluded.empty_run,
				held_anything = excluded.held_anything
		"#,
		named_params! {
			":installation": installation.0,
			":purse": purse.0,
			":next_index": position.next_index,
			":empty_run": position.empty_run,
			":held_anything": position.held_anything,
		},
	)?;
	Ok(())
}

/// Records that a scan of each of `installations` has finished.
///
/// The next scan of their purses starts at index 0. A key that held nothing when it was read can
/// hold something later, for example when a transaction from before a reinstall lands.
pub fn finish_scans(
	tx: &Transaction<'_>,
	installations: &[InstallationId],
) -> Result<(), DbError> {
	installations.iter().try_for_each(|installation| finish_scan(tx, *installation))
}

fn finish_scan(tx: &Transaction<'_>, installation: InstallationId) -> Result<(), DbError> {
	tx.execute(
		r#"
			UPDATE coinage_installation
			SET first_scan_done = 1
			WHERE id = :id
		"#,
		named_params! { ":id": installation.0 },
	)?;
	tx.execute(
		r#"
			UPDATE coinage_scan_position
			SET finished_scans_end = MAX(finished_scans_end, next_index),
				next_index = 0,
				empty_run = 0,
				held_anything = 0
			WHERE installation = :installation
		"#,
		named_params! { ":installation": installation.0 },
	)?;
	Ok(())
}
