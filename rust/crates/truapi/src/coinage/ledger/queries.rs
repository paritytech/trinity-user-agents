//! Queries that the ledger's tables share: decoded rows, and the settings
//! table.

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, OptionalExtension, Transaction, named_params, types::Type};

use crate::store::DbError;

/// The value stored under `name`, or none when nothing is.
pub fn read_setting<T: Decode>(conn: &Connection, name: &str) -> Result<Option<T>, DbError> {
	let stored = conn
		.query_row(
			"SELECT value FROM coinage_setting WHERE name = :name",
			named_params! { ":name": name },
			|row| decode(row, 0),
		)
		.optional()?;
	Ok(stored)
}

/// Stores `value` under `name`, in place of any earlier one.
pub fn write_setting(tx: &Transaction<'_>, name: &str, value: &impl Encode) -> Result<(), DbError> {
	tx.execute(
		"INSERT INTO coinage_setting (name, value) VALUES (:name, :value)
		 ON CONFLICT (name) DO UPDATE SET value = excluded.value",
		named_params! { ":name": name, ":value": value.encode() },
	)?;
	Ok(())
}

/// Every row of `sql`, mapped.
pub fn rows<T>(
	conn: &Connection,
	sql: &str,
	mut map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, DbError> {
	let mut statement = conn.prepare_cached(sql)?;
	let mapped = statement.query_map([], |row| map(row))?;
	Ok(mapped.collect::<Result<_, _>>()?)
}

/// Column `index` of `row`, SCALE-decoded.
pub fn decode<T: Decode>(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<T> {
	let bytes: Vec<u8> = row.get(index)?;
	decode_bytes(&bytes, index)
}

/// Column `index` of `row`, SCALE-decoded, or none when it is null.
pub fn decode_optional<T: Decode>(
	row: &rusqlite::Row<'_>,
	index: usize,
) -> rusqlite::Result<Option<T>> {
	let bytes: Option<Vec<u8>> = row.get(index)?;
	bytes.map(|bytes| decode_bytes(&bytes, index)).transpose()
}

fn decode_bytes<T: Decode>(mut bytes: &[u8], column: usize) -> rusqlite::Result<T> {
	T::decode(&mut bytes).map_err(|error| {
		rusqlite::Error::FromSqlConversionFailure(column, Type::Blob, Box::new(error))
	})
}

/// The failure to read column `column` for `reason`.
pub fn conversion_error(column: usize, reason: &'static str) -> rusqlite::Error {
	rusqlite::Error::FromSqlConversionFailure(column, Type::Integer, reason.into())
}
