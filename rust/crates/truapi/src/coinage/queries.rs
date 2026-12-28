//! Helpers that the queries of the layer's tables share. They read rows, and
//! columns that hold exponents, names of variants or SCALE-encoded values.

use core::{any::type_name, str::FromStr};

use parity_scale_codec::Decode;
use rusqlite::{
	Connection, Row,
	types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, Type, ValueRef},
};

use super::Exponent;
use crate::store::DbError;

/// Every row of `sql`, mapped.
pub fn rows<T>(
	conn: &Connection,
	sql: &str,
	mut map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, DbError> {
	let mut statement = conn.prepare_cached(sql)?;
	let mapped = statement.query_map([], |row| map(row))?;
	Ok(mapped.collect::<Result<_, _>>()?)
}

/// Column `index` of `row`, SCALE-decoded.
pub fn decode<T: Decode>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
	let bytes: Vec<u8> = row.get(index)?;
	decode_bytes(&bytes, index)
}

/// Column `index` of `row`, SCALE-decoded, or none when it is null.
pub fn decode_optional<T: Decode>(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<T>> {
	let bytes: Option<Vec<u8>> = row.get(index)?;
	bytes.map(|bytes| decode_bytes(&bytes, index)).transpose()
}

fn decode_bytes<T: Decode>(mut bytes: &[u8], column: usize) -> rusqlite::Result<T> {
	T::decode(&mut bytes).map_err(|error| {
		rusqlite::Error::FromSqlConversionFailure(column, Type::Blob, Box::new(error))
	})
}

/// Column `column` of `row`, which holds the name of a variant of `Name`.
pub fn read_name<Name: FromStr>(row: &Row<'_>, column: &str) -> rusqlite::Result<Name> {
	let stored: String = row.get(column)?;
	parse_name(&stored)
}

/// The same for a column that can be null.
pub fn read_optional_name<Name: FromStr>(
	row: &Row<'_>,
	column: &str,
) -> rusqlite::Result<Option<Name>> {
	let stored: Option<String> = row.get(column)?;
	stored.map(|stored| parse_name(&stored)).transpose()
}

fn parse_name<Name: FromStr>(stored: &str) -> rusqlite::Result<Name> {
	stored.parse().map_err(|_| unknown_name(type_name::<Name>(), stored))
}

/// The failure to read `stored` as the name of a `kind`.
pub fn unknown_name(kind: &str, stored: &str) -> rusqlite::Error {
	let reason = format!("{stored:?} is not the name of a {kind}");
	rusqlite::Error::FromSqlConversionFailure(0, Type::Text, reason.into())
}

/// The failure to read column `column` for `reason`.
pub fn conversion_error(column: usize, reason: &'static str) -> rusqlite::Error {
	rusqlite::Error::FromSqlConversionFailure(column, Type::Integer, reason.into())
}

impl ToSql for Exponent {
	fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
		Ok(ToSqlOutput::from(self.get()))
	}
}

impl FromSql for Exponent {
	fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
		let raw = u8::column_result(value)?;
		Self::new(raw).ok_or_else(|| FromSqlError::OutOfRange(i64::from(raw)))
	}
}
