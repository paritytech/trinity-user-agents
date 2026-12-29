//! Reads of the stored rows of single assets and records.

use parity_scale_codec::Encode;
use rusqlite::{Connection, OptionalExtension, named_params};

use crate::{
	coinage::{Asset, operation::OpKey, queries::decode},
	durable::{self, DomainId, DurableTxId, DurableTxState, DurableTxStatus},
	store::DbError,
};

/// Whether `asset` is an input of a transaction that has not failed. Two
/// operations cannot take the same asset because of this check.
pub fn is_held(conn: &Connection, asset: &Asset) -> Result<bool, DbError> {
	let consumers = consumer_records(conn, asset)?;
	any_not_failed(conn, &consumers)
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

/// The one record that creates `asset`.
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
