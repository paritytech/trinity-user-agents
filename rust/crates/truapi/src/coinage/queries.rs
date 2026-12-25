//! Helpers that the queries of the layer's tables share. They read rows, and
//! columns that hold SCALE-encoded values.

use parity_scale_codec::Decode;
use rusqlite::{Connection, types::Type};

use crate::store::DbError;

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
