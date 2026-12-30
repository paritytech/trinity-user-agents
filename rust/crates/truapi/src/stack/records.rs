//! Where the core keeps the last descriptor it verified for a stack, so the
//! next start does not go back to the bundled copy.

use crate::storage::Storage;
use std::sync::Arc;

use truapi::latest::GenericError;

use super::held::CopyRules;
use crate::platform::{SettingsKey, SettingsStorage};

/// The store of each stack's descriptor record. A record is opaque to the
/// store.
#[async_trait::async_trait]
pub trait StackRecords: Send + Sync {
	/// The record stored for `stack_id`, or `None` when there is none.
	async fn read_stack_record(&self, stack_id: &str) -> Result<Option<Vec<u8>>, GenericError>;

	/// Stores `record` for `stack_id`, unless `check` keeps the record already
	/// there. Two runtimes can refresh at once while a host rebuilds its
	/// runtime, and the slower one must not put an older copy back, except
	/// for a stack without a key, whose record is always replaced. A store
	/// checks and writes in one transaction where it can.
	///
	/// `check` judges the stored record under the writing build's rules. Two
	/// builds with different reserved values or bundled copies can share a
	/// store, such as two deployments on one web origin, and each ignores the
	/// record the other takes. Only a fetch that the build takes or finds
	/// unchanged replaces such a record, so the store settles on the record
	/// of the build that takes the published copy.
	async fn write_stack_record(
		&self,
		stack_id: &str,
		record: Vec<u8>,
		check: ReplaceCheck,
	) -> Result<(), GenericError>;
}

/// A record to store, and the check for storing it.
pub struct RecordWrite {
	/// The record.
	pub record: Vec<u8>,
	/// Whether `record` may replace the one already stored.
	pub check: ReplaceCheck,
}

/// Whether a record may replace the one stored for its stack: not when the
/// stored one holds a copy that passes the core's rules at a higher
/// `sequence`.
///
/// A record with a copy the core took replaces any other stored record. The
/// core never starts from one it ignores, so keeping it would block every
/// lower `sequence`. A record that only drops the `ETag` of the copy the core
/// held replaces no record the core ignores: that record may be one another
/// build sharing the store takes.
///
/// A stack without a key has no rollback protection (RFC 1), so its record
/// is always replaced.
pub struct ReplaceCheck {
	rules: CopyRules,
	sequence: Option<u32>,
	replaces_ignored: bool,
}

impl ReplaceCheck {
	/// The check for storing `record`, which holds a copy the core took,
	/// under `rules`.
	pub fn new(rules: CopyRules, record: &[u8]) -> Self {
		let sequence = passing_sequence(&rules, record);
		Self { rules, sequence, replaces_ignored: true }
	}

	/// The check for storing `record`, the copy the core held stored again
	/// without its `ETag`, under `rules`.
	pub fn without_etag(rules: CopyRules, record: &[u8]) -> Self {
		Self { replaces_ignored: false, ..Self::new(rules, record) }
	}

	/// Whether the record may replace `existing`.
	#[must_use]
	pub fn replaces(&self, existing: &[u8]) -> bool {
		if self.rules.pointer().key().is_none() {
			return true;
		}
		match passing_sequence(&self.rules, existing) {
			Some(existing) => Some(existing) <= self.sequence,
			None => self.replaces_ignored,
		}
	}
}

/// The `sequence` of the copy in `record`, or `None` when it holds none that
/// passes `rules`.
fn passing_sequence(rules: &CopyRules, record: &[u8]) -> Option<u32> {
	rules.stored_copy(record).ok().flatten().map(|copy| copy.descriptor.sequence)
}

/// The stack's record kept in a host's [`SettingsStorage`], under
/// [`SettingsKey::StackRecord`]. A browser core keeps it there with the
/// rest of its data; a native core uses its own database instead.
pub struct CoreStorageRecords(Arc<dyn SettingsStorage>);

impl CoreStorageRecords {
	/// The record store in `storage`.
	pub fn new(storage: Arc<dyn SettingsStorage>) -> Self {
		Self(storage)
	}
}

#[async_trait::async_trait]
impl StackRecords for CoreStorageRecords {
	async fn read_stack_record(&self, stack_id: &str) -> Result<Option<Vec<u8>>, GenericError> {
		self.0
			.read_slot(SettingsKey::StackRecord { stack_id: stack_id.to_string() })
			.await
	}

	/// Reads the stored record before it writes. The two steps are not one
	/// transaction, since core storage has none, so a second runtime writing
	/// in between can still be overwritten.
	async fn write_stack_record(
		&self,
		stack_id: &str,
		record: Vec<u8>,
		check: ReplaceCheck,
	) -> Result<(), GenericError> {
		let key = SettingsKey::StackRecord { stack_id: stack_id.to_string() };
		let stored = self.0.read_slot(key.clone()).await?;
		if stored.is_some_and(|stored| !check.replaces(&stored)) {
			return Ok(());
		}
		self.0.write_slot(key, record).await
	}
}

#[cfg(not(target_arch = "wasm32"))]
#[async_trait::async_trait]
impl StackRecords for crate::store::Db {
	async fn read_stack_record(&self, stack_id: &str) -> Result<Option<Vec<u8>>, GenericError> {
		let stack_id = stack_id.to_string();
		self.read(move |conn| Ok(stored_record(conn, &stack_id)?))
			.await
			.map_err(|error| error.to_string().into())
	}

	async fn write_stack_record(
		&self,
		stack_id: &str,
		record: Vec<u8>,
		check: ReplaceCheck,
	) -> Result<(), GenericError> {
		let stack_id = stack_id.to_string();
		self.write(move |tx| {
			let stored = stored_record(tx, &stack_id)?;
			if stored.is_some_and(|stored| !check.replaces(&stored)) {
				return Ok(());
			}
			tx.execute(
				"INSERT INTO stack_record (stack_id, record) VALUES (?1, ?2)
				 ON CONFLICT (stack_id) DO UPDATE SET record = excluded.record",
				rusqlite::params![stack_id, record],
			)?;
			Ok(())
		})
		.await
		.map_err(|error| error.to_string().into())
	}
}

/// The record stored for `stack_id`, read in the caller's transaction.
#[cfg(not(target_arch = "wasm32"))]
fn stored_record(conn: &rusqlite::Connection, stack_id: &str) -> rusqlite::Result<Option<Vec<u8>>> {
	use rusqlite::OptionalExtension;

	conn.query_row("SELECT record FROM stack_record WHERE stack_id = ?1", [stack_id], |row| {
		row.get(0)
	})
	.optional()
}

#[cfg(test)]
mod tests;
