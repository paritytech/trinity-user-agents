//! C1 · Registration: the rows that tie each of the durability layer's
//! records to this layer's assets: the inputs its transaction consumes, the
//! outputs it creates, and its operation.
//!
//! These rows are the only place an asset's use is recorded. They are written
//! in the registration callback of the durability layer's registration, so
//! the rows and the record commit together or not at all (invariant 1), and
//! they are never deleted.

mod registrations;
mod row_check;

pub use registrations::{RecordFacts, Registrations, load};

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use self::row_check::RowCheck;
use super::{Asset, operation::OpKey, queries::decode};
use crate::{
	durable::{self, DomainId, DurableTxId, DurableTxState, DurableTxStatus},
	store::DbError,
};

/// The domain of every coinage transaction except the installation
/// registry's append.
pub fn coinage_domain() -> DomainId {
	DomainId::new("coinage")
}

/// The domain of the installation registry's append, on Asset Hub.
pub fn registry_domain() -> DomainId {
	DomainId::new("coinage-registry")
}

/// What one record's transaction consumes and creates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Encode, Decode)]
pub struct Rows {
	/// The assets it consumes.
	pub inputs: Vec<Asset>,
	/// The fresh assets it creates; never a peer's coin.
	pub outputs: Vec<Asset>,
}

/// Which inputs with a disclosure mark a registration may take
/// (invariant 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
	/// None.
	Ordinary,
	/// A coin this layer exported, claimed like any payee would.
	Import,
	/// A marked coin still in its account, moved to a fresh account.
	Reclaim,
}

/// Why a registration was refused. Nothing was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
pub enum RegisterError {
	/// The asset is an input of a transaction that has not failed
	/// (invariant 2).
	#[display("the asset is already an input of another transaction")]
	InputTaken(#[error(not(source))] Asset),
	/// The output is already recorded, or is a peer's coin (invariant 3).
	#[display("the output is not fresh")]
	OutputNotFresh(#[error(not(source))] Asset),
	/// The input's secret may have been disclosed (invariant 4).
	#[display("the input's secret may have been disclosed")]
	Disclosed(#[error(not(source))] Asset),
}

/// Checks every row of `records` and writes them all, or returns the first
/// failure and writes nothing.
///
/// Runs in the registration callback, inside the durability layer's
/// registration transaction, after the records are inserted; `records` pairs
/// each record with its rows in the order they were planned.
pub fn register(
	tx: &Transaction<'_>,
	domain: &DomainId,
	operation: &OpKey,
	admission: Admission,
	records: &[(DurableTxId, Rows)],
) -> Result<Result<(), RegisterError>, DbError> {
	let mut check = RowCheck::new(tx, admission);
	for (_, rows) in records {
		if let Some(refusal) = check.find_refusal(rows)? {
			return Ok(Err(refusal));
		}
	}
	for (record, rows) in records {
		insert_record(tx, *record, domain, operation)?;
		insert_rows(tx, *record, rows)?;
	}
	Ok(Ok(()))
}

fn insert_record(
	tx: &Transaction<'_>,
	record: DurableTxId,
	domain: &DomainId,
	operation: &OpKey,
) -> Result<(), DbError> {
	tx.execute(
		"INSERT INTO coinage_record (record, domain, operation)
		 VALUES (:record, :domain, :operation)",
		named_params! {
			":record": record.0,
			":domain": domain.as_str(),
			":operation": operation.encode(),
		},
	)?;
	Ok(())
}

fn insert_rows(tx: &Transaction<'_>, record: DurableTxId, rows: &Rows) -> Result<(), DbError> {
	for input in &rows.inputs {
		tx.execute(
			"INSERT INTO coinage_input (asset, record) VALUES (:asset, :record)",
			named_params! { ":asset": input.encode(), ":record": record.0 },
		)?;
	}
	for output in &rows.outputs {
		tx.execute(
			"INSERT INTO coinage_output (asset, record) VALUES (:asset, :record)",
			named_params! { ":asset": output.encode(), ":record": record.0 },
		)?;
	}
	Ok(())
}

/// Whether `asset` is an input of a transaction that has not failed: the
/// layer's one form of mutual exclusion (invariant 2).
pub fn is_held(conn: &Connection, asset: &Asset) -> Result<bool, DbError> {
	let consumers = consumer_records(conn, asset)?;
	any_not_failed(conn, &consumers)
}

/// The one record that creates `asset` (invariant 3).
pub fn creator(conn: &Connection, asset: &Asset) -> Result<Option<DurableTxId>, DbError> {
	let record: Option<i64> = conn
		.query_row(
			"SELECT record FROM coinage_output WHERE asset = :asset",
			named_params! { ":asset": asset.encode() },
			|row| row.get(0),
		)
		.optional()?;
	Ok(record.map(DurableTxId))
}

/// Every record that has `asset` as an input.
fn consumer_records(conn: &Connection, asset: &Asset) -> Result<Vec<DurableTxId>, DbError> {
	let mut statement =
		conn.prepare_cached("SELECT record FROM coinage_input WHERE asset = :asset")?;
	let rows = statement.query_map(named_params! { ":asset": asset.encode() }, |row| {
		row.get::<_, i64>(0).map(DurableTxId)
	})?;
	Ok(rows.collect::<Result<_, _>>()?)
}

/// Whether any of `records` has not failed, by the durability layer's
/// status.
fn any_not_failed(conn: &Connection, records: &[DurableTxId]) -> Result<bool, DbError> {
	for record in records {
		let status = read_state(conn, *record)?.map(|state| state.status);
		let has_failed = matches!(status, Some(DurableTxStatus::Failure(_)));
		if !has_failed {
			return Ok(true);
		}
	}
	Ok(false)
}

/// The durability layer's state of one of this layer's records.
fn read_state(conn: &Connection, record: DurableTxId) -> Result<Option<DurableTxState>, DbError> {
	let stored: Option<(String, OpKey)> = conn
		.query_row(
			"SELECT domain, operation FROM coinage_record WHERE record = :record",
			named_params! { ":record": record.0 },
			|row| Ok((row.get(0)?, decode(row, 1)?)),
		)
		.optional()?;
	let Some((domain, operation)) = stored else { return Ok(None) };
	let states = durable::group(conn, &DomainId::new(domain), &operation.group())?;
	Ok(states.into_iter().find(|state| state.id == record))
}

#[cfg(test)]
mod tests;
