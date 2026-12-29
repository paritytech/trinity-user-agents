//! [`OperationProgress`]: tells whether an operation has changed since its next step was
//! planned.

use rusqlite::Connection;

use super::{
	Snapshot,
	operation::{self, OpKey, OperationEnd, OperationRecord},
	registration::count_operation_records,
};
use crate::store::DbError;

/// How far an operation has got. Its next step is planned on that, and is carried out only
/// while it is still so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationProgress {
	operation: OpKey,
	/// How many transactions the operation has registered. None of them is ever deleted.
	registered: usize,
	cancel_requested: bool,
	end: Option<OperationEnd>,
}

impl OperationProgress {
	/// How far `operation` has got in `view`.
	pub fn in_view(operation: &OperationRecord, view: &Snapshot) -> Self {
		let records = view.registrations().operation_records(&operation.key);
		Self::new(operation, records.count())
	}

	fn new(operation: &OperationRecord, registered: usize) -> Self {
		let OperationRecord { key, cancel_requested, end, .. } = operation;
		Self { operation: key.clone(), registered, cancel_requested: *cancel_requested, end: *end }
	}

	/// The key of the operation.
	pub fn operation(&self) -> &OpKey {
		&self.operation
	}

	/// Whether nothing has happened to the operation since: no transaction was registered, no
	/// cancellation requested and no end stored.
	pub fn is_current(&self, conn: &Connection) -> Result<bool, DbError> {
		let Some(operation) = operation::read(conn, &self.operation)? else { return Ok(false) };
		let registered = count_operation_records(conn, &self.operation)?;
		Ok(Self::new(&operation, registered) == *self)
	}
}
