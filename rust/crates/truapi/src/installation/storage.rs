//! The current installation's id in the core database. A store that names no
//! installation has never been used, because no backup contains the store.

use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use super::InstallationId;
use crate::store::DbError;

/// The id of the current installation, or none before one was created.
pub fn stored_installation_id(conn: &Connection) -> Result<Option<InstallationId>, DbError> {
	let id = conn.query_row("SELECT id FROM installation", [], |row| row.get(0)).optional()?;
	Ok(id.map(InstallationId))
}

/// The id of the current installation. When none is stored, it stores `fresh`
/// first, which must be random and never used before.
pub fn load_or_create_installation_id(
	tx: &Transaction<'_>,
	fresh: InstallationId,
) -> Result<InstallationId, DbError> {
	if let Some(stored) = stored_installation_id(tx)? {
		return Ok(stored);
	}
	tx.execute(
		"INSERT INTO installation (slot, id) VALUES (0, :id)",
		named_params! { ":id": fresh.0 },
	)?;
	Ok(fresh)
}

#[cfg(test)]
mod tests;
