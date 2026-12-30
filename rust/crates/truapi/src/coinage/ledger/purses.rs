//! The purses and their life cycle.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, Row, Transaction, named_params};

use crate::{
	coinage::{
		PurseId,
		queries::{read_name, rows, unknown_name},
	},
	store::DbError,
};

/// A purse's state, which only moves forward. A purse is never reopened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PurseState {
	/// It holds value and receives it.
	Open,
	/// Its value is being drained into `drain_into`.
	Deleting {
		/// The purse its value goes to.
		drain_into: PurseId,
	},
	/// It is drained, into `drained_into`.
	Closed {
		/// The purse its value went to.
		drained_into: PurseId,
	},
}

/// How a purse came into this store.
///
/// The core database stores the name of the variant, so a variant must not be
/// renamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum PurseOrigin {
	/// Every wallet has it from the start. Only the main purse is one.
	Inherent,
	/// [`create_purse`] made it on this store. Another installation may have given the same
	/// identifier to another product.
	Created,
	/// Recovery made it for value that it found under the identifier.
	Recovered,
}

/// A purse's metadata and state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurseRecord {
	/// Its identifier.
	pub id: PurseId,
	/// Its name.
	pub name: String,
	/// When it was created, in Unix seconds.
	pub created: u64,
	/// Opaque bytes its creator attached, which this layer never reads.
	pub tag: Vec<u8>,
	/// Its state.
	pub state: PurseState,
	/// How it came into this store.
	pub origin: PurseOrigin,
}

/// Why a purse deletion did not begin. Nothing was written.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum PurseDeletionError {
	/// The main purse cannot be deleted.
	#[error("the main purse cannot be deleted")]
	MainPurse,
	/// The purse already has a deletion open.
	#[error("the purse already has a deletion open")]
	DeletionOpen,
	/// The purse, or the purse to drain into, is not open, or they are the
	/// same purse.
	#[error("no such open purse")]
	PurseNotFound,
	/// The store failed.
	#[error(transparent)]
	Db(#[from] DbError),
}

/// Every purse ever created, closed ones included, by identifier.
pub fn all_purses(conn: &Connection) -> Result<BTreeMap<PurseId, PurseRecord>, DbError> {
	let query = r#"
		SELECT id, name, created_at, tag, state, drain_target, origin
		FROM coinage_purse
	"#;
	rows(conn, query, |row| {
		let purse = purse_record(row)?;
		Ok((purse.id, purse))
	})
}

/// Creates an open product purse and returns its identifier, which no purse of
/// this store had before.
pub fn create_purse(
	tx: &Transaction<'_>,
	name: String,
	tag: Vec<u8>,
	now: u64,
) -> Result<PurseId, DbError> {
	let id = next_purse_id(tx)?;
	tx.execute(
		r#"
			INSERT INTO coinage_purse (id, name, created_at, tag, state, origin)
			VALUES (:id, :name, :created_at, :tag, 'OPEN', 'CREATED')
		"#,
		named_params! { ":id": id.0, ":name": name, ":created_at": now, ":tag": tag },
	)?;
	Ok(id)
}

/// Creates the purse `id` for value that recovery found under it, unless the store has a
/// purse with this identifier.
///
/// Nobody knows any more which product the purse belonged to, so its tag is empty.
pub fn create_recovered_purse(tx: &Transaction<'_>, id: PurseId, now: u64) -> Result<(), DbError> {
	if read_purse_state(tx, id)?.is_some() {
		return Ok(());
	}
	let name = format!("Recovered purse {id}");
	tx.execute(
		r#"
			INSERT INTO coinage_purse (id, name, created_at, tag, state, origin)
			VALUES (:id, :name, :created_at, x'', 'OPEN', 'RECOVERED')
		"#,
		named_params! { ":id": id.0, ":name": name, ":created_at": now },
	)?;
	Ok(())
}

/// One past the largest product purse identifier. A closed purse keeps its row,
/// and an asset is only stored under a purse that has a row. So no identifier
/// that was ever used comes back.
fn next_purse_id(conn: &Connection) -> Result<PurseId, DbError> {
	let next = conn.query_row(
		r#"
			SELECT COALESCE(MAX(id) + 1, 0)
			FROM coinage_purse
			WHERE id != :main
		"#,
		named_params! { ":main": PurseId::MAIN.0 },
		|row| row.get(0),
	)?;
	Ok(PurseId(next))
}

/// Moves the open product purse `purse` to `Deleting`, draining into the
/// open purse `drain_into`.
pub fn begin_delete(
	tx: &Transaction<'_>,
	purse: PurseId,
	drain_into: PurseId,
) -> Result<(), PurseDeletionError> {
	check_deletable(tx, purse, drain_into)?;
	tx.execute(
		r#"
			UPDATE coinage_purse
			SET state = 'DELETING', drain_target = :drain_into
			WHERE id = :id
		"#,
		named_params! { ":id": purse.0, ":drain_into": drain_into.0 },
	)
	.map_err(DbError::from)?;
	Ok(())
}

/// Checks that `purse` can be deleted and drained into `drain_into`: both are
/// open, and they are not the same purse.
fn check_deletable(
	conn: &Connection,
	purse: PurseId,
	drain_into: PurseId,
) -> Result<(), PurseDeletionError> {
	if purse == PurseId::MAIN {
		return Err(PurseDeletionError::MainPurse);
	}
	match read_purse_state(conn, purse)? {
		Some(PurseState::Open) => {},
		Some(PurseState::Deleting { .. }) => return Err(PurseDeletionError::DeletionOpen),
		Some(PurseState::Closed { .. }) | None => return Err(PurseDeletionError::PurseNotFound),
	}
	let is_target_open = read_purse_state(conn, drain_into)? == Some(PurseState::Open);
	if drain_into == purse || !is_target_open {
		return Err(PurseDeletionError::PurseNotFound);
	}
	Ok(())
}

/// Moves a `Deleting` purse to `Closed`.
///
/// The row stays, so the identifier is not given out again, and
/// [`Snapshot::resolve_purse`](super::Snapshot::resolve_purse) still finds the
/// purse the value went to.
pub fn close_purse(tx: &Transaction<'_>, purse: PurseId) -> Result<(), DbError> {
	tx.execute(
		r#"
			UPDATE coinage_purse
			SET state = 'CLOSED'
			WHERE id = :id
				AND state = 'DELETING'
		"#,
		named_params! { ":id": purse.0 },
	)?;
	Ok(())
}

/// The state of the purse with the identifier `id`.
fn read_purse_state(conn: &Connection, id: PurseId) -> Result<Option<PurseState>, DbError> {
	let query = r#"
		SELECT state, drain_target
		FROM coinage_purse
		WHERE id = :id
	"#;
	let mut statement = conn.prepare_cached(query)?;
	Ok(statement.query_row(named_params! { ":id": id.0 }, purse_state).optional()?)
}

fn purse_record(row: &Row<'_>) -> rusqlite::Result<PurseRecord> {
	Ok(PurseRecord {
		id: PurseId(row.get("id")?),
		name: row.get("name")?,
		created: row.get("created_at")?,
		tag: row.get("tag")?,
		state: purse_state(row)?,
		origin: read_name(row, "origin")?,
	})
}

fn purse_state(row: &Row<'_>) -> rusqlite::Result<PurseState> {
	let state: String = row.get("state")?;
	let drain_target = || row.get("drain_target").map(PurseId);
	match state.as_str() {
		"OPEN" => Ok(PurseState::Open),
		"DELETING" => Ok(PurseState::Deleting { drain_into: drain_target()? }),
		"CLOSED" => Ok(PurseState::Closed { drained_into: drain_target()? }),
		other => Err(unknown_name("purse state", other)),
	}
}
