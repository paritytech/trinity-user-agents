//! C1 · Registration: the rows that tie each of the durability layer's
//! records to this layer's assets: the inputs its transaction consumes, the
//! outputs it creates, and its operation.
//!
//! These rows are the only place an asset's use is recorded. They are written
//! in the registration callback of the durability layer's registration, so
//! the rows and the record commit together or not at all (invariant 1), and
//! they are never deleted.

mod asset_checks;
mod registrations;

pub use registrations::{RecordFacts, Registrations, load};

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use self::asset_checks::find_refusal;
use super::{Asset, operation::OpKey, queries::decode};
use crate::{
	durable::{self, DomainId, DurableTxId, DurableTxState, DurableTxStatus},
	store::DbError,
};

/// The domain of every coinage transaction.
pub fn coinage_domain() -> DomainId {
	DomainId::new("coinage")
}

/// What one record's transaction consumes and creates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Encode, Decode)]
pub struct RecordAssets {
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
/// each record with its assets in the order they were planned.
pub fn register(
	tx: &Transaction<'_>,
	domain: &DomainId,
	operation: &OpKey,
	admission: Admission,
	records: &[(DurableTxId, RecordAssets)],
) -> Result<Result<(), RegisterError>, DbError> {
	if let Some(refusal) = find_refusal(tx, admission, records)? {
		return Ok(Err(refusal));
	}
	for (record, assets) in records {
		insert_record(tx, *record, domain, operation)?;
		insert_assets(tx, *record, assets)?;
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
		r#"
			INSERT INTO coinage_record (record, domain, operation)
			VALUES (:record, :domain, :operation)
		"#,
		named_params! {
			":record": record.0,
			":domain": domain.as_str(),
			":operation": operation.encode(),
		},
	)?;
	Ok(())
}

fn insert_assets(
	tx: &Transaction<'_>,
	record: DurableTxId,
	assets: &RecordAssets,
) -> Result<(), DbError> {
	for input in &assets.inputs {
		tx.execute(
			r#"
				INSERT INTO coinage_input (asset, record)
				VALUES (:asset, :record)
			"#,
			named_params! { ":asset": input.encode(), ":record": record.0 },
		)?;
	}
	for output in &assets.outputs {
		tx.execute(
			r#"
				INSERT INTO coinage_output (asset, record)
				VALUES (:asset, :record)
			"#,
			named_params! { ":asset": output.encode(), ":record": record.0 },
		)?;
	}
	Ok(())
}

/// How many records `operation` has. None of them is ever deleted.
pub fn count_operation_records(conn: &Connection, operation: &OpKey) -> Result<usize, DbError> {
	let count = conn.query_row(
		r#"
			SELECT COUNT(*)
			FROM coinage_record
			WHERE operation = :operation
		"#,
		named_params! { ":operation": operation.encode() },
		|row| row.get(0),
	)?;
	Ok(count)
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
			r#"
				SELECT record
				FROM coinage_output
				WHERE asset = :asset
			"#,
			named_params! { ":asset": asset.encode() },
			|row| row.get(0),
		)
		.optional()?;
	Ok(record.map(DurableTxId))
}

/// Every record that has `asset` as an input.
fn consumer_records(conn: &Connection, asset: &Asset) -> Result<Vec<DurableTxId>, DbError> {
	let query = r#"
		SELECT record
		FROM coinage_input
		WHERE asset = :asset
	"#;
	let mut statement = conn.prepare_cached(query)?;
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
			r#"
				SELECT domain, operation
				FROM coinage_record
				WHERE record = :record
			"#,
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
