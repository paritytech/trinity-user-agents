//! The current installation's id in the core database. A store that names no
//! installation has never been used, because no backup contains the store.

use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use super::InstallationId;
use crate::store::DbError;

/// The id of the current installation, or none before one was created.
pub fn stored_installation_id(conn: &Connection) -> Result<Option<InstallationId>, DbError> {
	Ok(stored_installation(conn)?.map(|stored| stored.id))
}

/// The current installation as the store keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredInstallation {
	/// Its id.
	pub id: InstallationId,
	/// When the id was stored, in Unix seconds.
	pub created_at: u64,
}

/// The current installation. When none is stored, it stores `fresh` first, with
/// the time `now` in Unix seconds. `fresh` must be random and never used before.
pub fn load_or_create_installation(
	tx: &Transaction<'_>,
	fresh: InstallationId,
	now: u64,
) -> Result<StoredInstallation, DbError> {
	if let Some(stored) = stored_installation(tx)? {
		return Ok(stored);
	}
	tx.execute(
		"INSERT INTO installation (slot, id, created_at) VALUES (0, :id, :now)",
		named_params! { ":id": fresh.0, ":now": now as i64 },
	)?;
	Ok(StoredInstallation { id: fresh, created_at: now })
}

fn stored_installation(conn: &Connection) -> Result<Option<StoredInstallation>, DbError> {
	let stored = conn.query_row("SELECT id, created_at FROM installation", [], |row| {
		let created_at: i64 = row.get(1)?;
		Ok(StoredInstallation { id: InstallationId(row.get(0)?), created_at: created_at as u64 })
	});
	Ok(stored.optional()?)
}

#[cfg(test)]
mod tests;
