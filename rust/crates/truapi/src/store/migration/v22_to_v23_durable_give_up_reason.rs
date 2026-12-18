//! Schema version 23: a transaction its policy gave up keeps the reason the
//! policy gave.

use rusqlite_migration::M;

/// Adds `durable_tx.give_up_reason`, the bytes a policy gave up a
/// transaction with. Only the transaction's domain reads them. Rows failed
/// before version 23, and rows failed for another cause, have none.
pub fn add_durable_give_up_reason() -> M<'static> {
	M::up("ALTER TABLE durable_tx ADD COLUMN give_up_reason BLOB;")
}

#[cfg(test)]
mod tests;
