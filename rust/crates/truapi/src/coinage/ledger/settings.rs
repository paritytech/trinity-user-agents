//! The ledger's settings: one value under each name.

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use crate::{coinage::queries::decode, store::DbError};

/// The value stored under `name`, or none when nothing is.
pub fn read_setting<T: Decode>(conn: &Connection, name: &str) -> Result<Option<T>, DbError> {
	let stored = conn
		.query_row(
			r#"
				SELECT value
				FROM coinage_setting
				WHERE name = :name
			"#,
			named_params! { ":name": name },
			|row| decode(row, 0),
		)
		.optional()?;
	Ok(stored)
}

/// Stores `value` under `name`, in place of any earlier one.
pub fn write_setting(tx: &Transaction<'_>, name: &str, value: &impl Encode) -> Result<(), DbError> {
	tx.execute(
		r#"
			INSERT INTO coinage_setting (name, value)
			VALUES (:name, :value)
			ON CONFLICT (name) DO UPDATE
			SET value = excluded.value
		"#,
		named_params! { ":name": name, ":value": value.encode() },
	)?;
	Ok(())
}
