//! [`PlannedStep`]: one step of an operation that runs in steps, as it was planned.
//!
//! An offload and a top-up decide a step from one read of the ledger, and carry it out
//! in a later store transaction. Two runs can overlap in between, for example the
//! caller's first step and the one of a new block. The input of a transaction would
//! refuse the second registration, but a load has no input, and two unloads of one
//! payment can take different entries. So the store transaction checks here that the
//! operation is still the one that the step was planned on.

use rusqlite::Connection;

use super::{
	Snapshot,
	operation::{self, OpKey, OperationEnd, OperationRecord, StepWait},
	registration::count_operation_records,
};
use crate::store::{Db, DbError};

/// A step of an operation, and what the operation had done when the step was planned.
#[derive(Clone, Debug)]
pub struct PlannedStep {
	operation: OpKey,
	planned_on: OperationProgress,
}

/// What an operation has done so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OperationProgress {
	/// How many transactions it has registered. None of them is ever deleted.
	registered: usize,
	cancel_requested: bool,
	end: Option<OperationEnd>,
}

impl OperationProgress {
	fn new(operation: Option<&OperationRecord>, registered: usize) -> Self {
		let cancel_requested = operation.is_some_and(|operation| operation.cancel_requested);
		let end = operation.and_then(|operation| operation.end);
		Self { registered, cancel_requested, end }
	}
}

impl PlannedStep {
	/// A step of `operation` that is planned on `view`.
	pub fn new(view: &Snapshot, operation: &OpKey) -> Self {
		let registered = view.registrations().operation_records(operation).count();
		let planned_on = OperationProgress::new(view.operation(operation), registered);
		Self { operation: operation.clone(), planned_on }
	}

	/// The key of the operation.
	pub fn operation(&self) -> &OpKey {
		&self.operation
	}

	/// Whether nothing happened to the operation since the step was planned: no
	/// transaction was registered, no cancellation requested and no end stored.
	pub fn is_current(&self, conn: &Connection) -> Result<bool, DbError> {
		let operation = operation::read(conn, &self.operation)?;
		let registered = count_operation_records(conn, &self.operation)?;
		Ok(OperationProgress::new(operation.as_ref(), registered) == self.planned_on)
	}

	/// Stores what the operation waits for before its next step. A step that is not
	/// current stores nothing.
	pub async fn store_wait(&self, store: &Db, wait: StepWait) -> Result<(), DbError> {
		let step = self.clone();
		let write = store.write(move |tx| {
			if step.is_current(tx)? {
				operation::record_step_wait(tx, &step.operation, wait)?;
			}
			Ok(())
		});
		write.await
	}

	/// Stores the end of the operation, and logs one that is short of its amount. A step
	/// that is not current stores nothing.
	pub async fn store_end(&self, store: &Db, end: OperationEnd) -> Result<(), DbError> {
		let step = self.clone();
		let write = store.write(move |tx| {
			let is_current = step.is_current(tx)?;
			if is_current {
				operation::record_end(tx, &step.operation, end)?;
			}
			Ok(is_current)
		});
		if write.await? && end != OperationEnd::Done {
			tracing::warn!(?end, "a coinage operation ends short of its amount");
		}
		Ok(())
	}
}
