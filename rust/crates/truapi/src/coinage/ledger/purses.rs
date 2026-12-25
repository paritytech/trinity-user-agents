//! The purses and their life cycle (invariant 7).

use std::collections::{BTreeMap, BTreeSet};

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use super::assets::{Asset, all_assets};
use crate::{
	coinage::{
		PurseId,
		queries::{decode, rows},
	},
	store::DbError,
};

/// A purse's state, which only moves forward (invariant 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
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

/// A purse's metadata and state.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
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
}

impl PurseRecord {
	/// The main purse of a wallet that was created at `now`.
	pub fn main(now: u64) -> Self {
		Self {
			id: PurseId::MAIN,
			name: String::new(),
			created: now,
			tag: Vec::new(),
			state: PurseState::Open,
		}
	}

	/// The purse `id` as a reconstruction creates it when it finds value there and
	/// no backup names the purse. The empty tag says that it belongs to no product.
	fn recovered(id: PurseId, now: u64) -> Self {
		Self {
			id,
			name: format!("Recovered purse {id}"),
			created: now,
			tag: Vec::new(),
			state: PurseState::Open,
		}
	}
}

/// Why a purse deletion was refused.
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
pub enum PurseDeletionError {
	/// The main purse cannot be deleted.
	#[display("the main purse cannot be deleted")]
	MainPurse,
	/// The purse already has a deletion open.
	#[display("the purse already has a deletion open")]
	DeletionOpen,
	/// The purse, or the purse to drain into, is not open, or they are the
	/// same purse.
	#[display("no such open purse")]
	PurseNotFound,
}

/// Every purse ever created, closed ones included, by identifier.
pub fn all_purses(conn: &Connection) -> Result<BTreeMap<PurseId, PurseRecord>, DbError> {
	let query = r#"
		SELECT record
		FROM coinage_purse
	"#;
	let stored = rows(conn, query, |row| decode::<PurseRecord>(row, 0))?;
	Ok(stored.into_iter().map(|purse| (purse.id, purse)).collect())
}

/// Creates a product purse, open, with the identifier one past the largest
/// product purse identifier the layer knows of: every purse it has created,
/// those a backup restored, and any a reconstruction found.
pub fn create_purse(
	tx: &Transaction<'_>,
	name: String,
	tag: Vec<u8>,
	now: u64,
) -> Result<PurseId, DbError> {
	let id = next_purse_id(tx)?;
	let purse = PurseRecord { id, name, created: now, tag, state: PurseState::Open };
	write_purse(tx, &purse)?;
	mark_created_here(tx, id)?;
	Ok(id)
}

/// Marks `purse` as one that this installation gave its identifier to.
fn mark_created_here(tx: &Transaction<'_>, purse: PurseId) -> Result<(), DbError> {
	tx.execute(
		r#"
			UPDATE coinage_purse
			SET created_here = 1
			WHERE id = :id
		"#,
		named_params! { ":id": purse.0 },
	)?;
	Ok(())
}

/// The purses that [`create_purse`] made on this store. A purse of a restored
/// backup, a recovered one and the main purse are not among them.
pub fn purses_created_here(conn: &Connection) -> Result<BTreeSet<PurseId>, DbError> {
	let query = r#"
		SELECT id
		FROM coinage_purse
		WHERE created_here = 1
	"#;
	let created = rows(conn, query, |row| Ok(PurseId(row.get(0)?)))?;
	Ok(created.into_iter().collect())
}

/// Creates `purse` for the value that a reconstruction found there, unless the
/// store has a purse with that identifier.
pub fn ensure_recovered_purse(
	tx: &Transaction<'_>,
	purse: PurseId,
	now: u64,
) -> Result<(), DbError> {
	if read_purse(tx, purse)?.is_none() {
		write_purse(tx, &PurseRecord::recovered(purse, now))?;
	}
	Ok(())
}

/// One past the largest product purse identifier among the stored purses and
/// the purses of the stored assets.
fn next_purse_id(conn: &Connection) -> Result<PurseId, DbError> {
	let created = all_purses(conn)?;
	let assets = all_assets(conn)?;
	let found = assets.keys().filter_map(Asset::purse);
	let product_purses =
		created.keys().copied().chain(found).filter(|purse| *purse != PurseId::MAIN);
	let next = product_purses.map(|purse| purse.0 + 1).max().unwrap_or(0);
	Ok(PurseId(next))
}

/// Moves the open product purse `purse` to `Deleting`, draining into the
/// open purse `drain_into`.
pub fn begin_delete(
	tx: &Transaction<'_>,
	purse: PurseId,
	drain_into: PurseId,
) -> Result<Result<(), PurseDeletionError>, DbError> {
	let deletable = match find_deletable_purse(tx, purse, drain_into)? {
		Ok(deletable) => deletable,
		Err(refusal) => return Ok(Err(refusal)),
	};
	let deleting = PurseRecord { state: PurseState::Deleting { drain_into }, ..deletable };
	write_purse(tx, &deleting)?;
	Ok(Ok(()))
}

/// The record of `purse` if it can be deleted and drained into `drain_into`:
/// both are open, and they are not the same purse.
fn find_deletable_purse(
	conn: &Connection,
	purse: PurseId,
	drain_into: PurseId,
) -> Result<Result<PurseRecord, PurseDeletionError>, DbError> {
	if purse == PurseId::MAIN {
		return Ok(Err(PurseDeletionError::MainPurse));
	}
	let Some(record) = read_purse(conn, purse)? else {
		return Ok(Err(PurseDeletionError::PurseNotFound));
	};
	match record.state {
		PurseState::Deleting { .. } => return Ok(Err(PurseDeletionError::DeletionOpen)),
		PurseState::Closed { .. } => return Ok(Err(PurseDeletionError::PurseNotFound)),
		PurseState::Open => {},
	}
	let target = read_purse(conn, drain_into)?;
	let is_target_open = target.is_some_and(|target| target.state == PurseState::Open);
	if drain_into == purse || !is_target_open {
		return Ok(Err(PurseDeletionError::PurseNotFound));
	}
	Ok(Ok(record))
}

/// Moves a `Deleting` purse to `Closed`.
pub fn close_purse(tx: &Transaction<'_>, purse: PurseId) -> Result<(), DbError> {
	if let Some(mut record) = read_purse(tx, purse)? &&
		let PurseState::Deleting { drain_into } = record.state
	{
		record.state = PurseState::Closed { drained_into: drain_into };
		write_purse(tx, &record)?;
	}
	Ok(())
}

/// `SCALE(Vec<PurseRecord>)` of every purse ever created, closed ones
/// included, in the order of their identifiers.
pub fn purse_backup(conn: &Connection) -> Result<Vec<u8>, DbError> {
	let purses: Vec<PurseRecord> = all_purses(conn)?.into_values().collect();
	Ok(purses.encode())
}

/// The purse with the identifier `id`.
pub fn read_purse(conn: &Connection, id: PurseId) -> Result<Option<PurseRecord>, DbError> {
	let purse = conn
		.query_row(
			r#"
				SELECT record
				FROM coinage_purse
				WHERE id = :id
			"#,
			named_params! { ":id": id.0 },
			|row| decode(row, 0),
		)
		.optional()?;
	Ok(purse)
}

/// Stores `purse` in place of any earlier record with its identifier.
pub fn write_purse(tx: &Transaction<'_>, purse: &PurseRecord) -> Result<(), DbError> {
	tx.execute(
		r#"
			INSERT INTO coinage_purse (id, record)
			VALUES (:id, :record)
			ON CONFLICT (id) DO UPDATE
			SET record = excluded.record
		"#,
		named_params! { ":id": purse.id.0, ":record": purse.encode() },
	)?;
	Ok(())
}
