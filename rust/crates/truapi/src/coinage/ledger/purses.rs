//! The purses and their life cycle (invariant 7).

use std::collections::BTreeMap;

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use super::Asset;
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
}

/// Why a purse deletion or the layer's first start was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
pub enum LedgerError {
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
	/// The purse backup does not decode.
	#[display("the purse backup does not decode")]
	UndecodableStore,
}

/// Every purse ever created, closed ones included, by identifier.
pub fn all_purses(conn: &Connection) -> Result<BTreeMap<PurseId, PurseRecord>, DbError> {
	let stored =
		rows(conn, "SELECT record FROM coinage_purse", |row| decode::<PurseRecord>(row, 0))?;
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
	Ok(id)
}

/// One past the largest product purse identifier among the stored purses and
/// the purses of the stored assets.
fn next_purse_id(conn: &Connection) -> Result<PurseId, DbError> {
	let created = rows(conn, "SELECT id FROM coinage_purse", |row| {
		Ok(PurseId(row.get::<_, i64>(0)? as u32))
	})?;
	let assets = rows(conn, "SELECT asset FROM coinage_asset", |row| decode::<Asset>(row, 0))?;
	let found = assets.iter().filter_map(Asset::purse);
	let product_purses = created.into_iter().chain(found).filter(|purse| *purse != PurseId::MAIN);
	let next = product_purses.map(|purse| purse.0 + 1).max().unwrap_or(0);
	Ok(PurseId(next))
}

/// Moves the open product purse `purse` to `Deleting`, draining into the
/// open purse `drain_into`.
pub fn begin_delete(
	tx: &Transaction<'_>,
	purse: PurseId,
	drain_into: PurseId,
) -> Result<Result<(), LedgerError>, DbError> {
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
) -> Result<Result<PurseRecord, LedgerError>, DbError> {
	if purse == PurseId::MAIN {
		return Ok(Err(LedgerError::MainPurse));
	}
	let Some(record) = read_purse(conn, purse)? else {
		return Ok(Err(LedgerError::PurseNotFound));
	};
	match record.state {
		PurseState::Deleting { .. } => return Ok(Err(LedgerError::DeletionOpen)),
		PurseState::Closed { .. } => return Ok(Err(LedgerError::PurseNotFound)),
		PurseState::Open => {},
	}
	let target = read_purse(conn, drain_into)?;
	let is_target_open = target.is_some_and(|target| target.state == PurseState::Open);
	if drain_into == purse || !is_target_open {
		return Ok(Err(LedgerError::PurseNotFound));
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
/// included.
pub fn purse_backup(conn: &Connection) -> Result<Vec<u8>, DbError> {
	let purses = rows(conn, "SELECT record FROM coinage_purse ORDER BY id", |row| {
		decode::<PurseRecord>(row, 0)
	})?;
	Ok(purses.encode())
}

/// The purse with the identifier `id`.
pub fn read_purse(conn: &Connection, id: PurseId) -> Result<Option<PurseRecord>, DbError> {
	let purse = conn
		.query_row(
			"SELECT record FROM coinage_purse WHERE id = :id",
			named_params! { ":id": id.0 },
			|row| decode(row, 0),
		)
		.optional()?;
	Ok(purse)
}

/// Stores `purse` in place of any earlier record with its identifier.
pub fn write_purse(tx: &Transaction<'_>, purse: &PurseRecord) -> Result<(), DbError> {
	tx.execute(
		"INSERT INTO coinage_purse (id, record) VALUES (:id, :record)
		 ON CONFLICT (id) DO UPDATE SET record = excluded.record",
		named_params! { ":id": purse.id.0, ":record": purse.encode() },
	)?;
	Ok(())
}
