//! The current installation's id in the core database. A store that names no
//! installation has never been used, because no backup contains the store.

use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use super::InstallationId;
use crate::store::DbError;

/// The current installation as the store keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredInstallation {
	id: InstallationId,
	created_at: u64,
}

impl StoredInstallation {
	/// Its id.
	pub fn id(&self) -> InstallationId {
		self.id
	}

	/// When the id was stored, in Unix seconds.
	pub fn created_at(&self) -> u64 {
		self.created_at
	}
}

/// The id of the current installation, or none before one was created.
pub fn stored_installation_id(conn: &Connection) -> Result<Option<InstallationId>, DbError> {
	Ok(stored_installation(conn)?.map(|stored| stored.id))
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
		r#"
			INSERT INTO installation (slot, id, created_at)
			VALUES (0, :id, :now)
		"#,
		named_params! { ":id": fresh.0, ":now": now },
	)?;
	Ok(StoredInstallation { id: fresh, created_at: now })
}

fn stored_installation(conn: &Connection) -> Result<Option<StoredInstallation>, DbError> {
	let query = r#"
		SELECT id, created_at
		FROM installation
	"#;
	let stored = conn.query_row(query, [], |row| {
		Ok(StoredInstallation { id: InstallationId(row.get(0)?), created_at: row.get(1)? })
	});
	Ok(stored.optional()?)
}

#[cfg(test)]
mod tests;
