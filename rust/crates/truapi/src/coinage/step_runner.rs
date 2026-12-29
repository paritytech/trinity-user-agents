//! The steps of an operation that goes on over several blocks, such as an external payment
//! or a top-up.
//!
//! A run plans the next step on one read of the ledger, and carries it out in a later store
//! transaction. Two runs can overlap in between, for example the first step, which the
//! caller runs, and the one of a new block. The registration refuses a second transaction
//! that takes the same input. But a load has no input, and two unloads of one payment can
//! take different entries. So the store transaction itself checks with
//! [`OperationProgress::is_current`] that nothing happened to the operation since the step was
//! planned, and one step is never carried out twice.

use rusqlite::Connection;

use super::{
	Snapshot,
	operation::{self, OpKey, OperationEnd, OperationRecord, Retry, StepWait},
	planning::PlanInput,
	registration::count_operation_records,
	start::{StartContext, StartError, StartRequest, start_next_step},
};
use crate::store::{Db, DbError};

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

/// Carries out the steps of operations that were planned on one state of the ledger. A step
/// that is not current any more changes nothing, and the next run plans again.
pub struct StepRunner<'a> {
	/// What starting transactions runs on.
	pub context: &'a StartContext<'a>,
	/// The shared store.
	pub store: &'a Db,
	/// The state of the ledger that the steps are planned on.
	pub view: &'a Snapshot,
	/// The current time, in Unix seconds.
	pub now: u64,
}

impl StepRunner<'_> {
	/// Starts the transactions of `input` as the next step of `operation`, and ends its
	/// stored wait. They are retried until `deadline`, in Unix seconds.
	///
	/// The start can be refused, for example because another operation took an input first.
	/// Nothing has changed then.
	pub async fn start_transactions(
		&self,
		operation: &OperationRecord,
		input: PlanInput,
		deadline: u64,
	) -> Result<(), DbError> {
		let planned_on = OperationProgress::in_view(operation, self.view);
		let (retry, request) = (Retry::Until(deadline), StartRequest::InputsChosen(input));
		match start_next_step(self.context, &planned_on, retry, request, self.now).await {
			Ok(_) => Ok(()),
			Err(StartError::Db(error)) => Err(error),
			Err(refusal @ (StartError::StepOutdated | StartError::InputTaken(_))) => {
				tracing::debug!(%refusal, "another run or operation was first");
				Ok(())
			},
			Err(refusal) => {
				tracing::warn!(%refusal, "the next step of an operation did not start");
				Ok(())
			},
		}
	}

	/// Stores what `operation` waits for before its next step. Writes nothing when that is
	/// stored already, because some operations are planned again at each block.
	pub async fn store_wait(
		&self,
		operation: &OperationRecord,
		wait: StepWait,
	) -> Result<(), DbError> {
		if operation.step_wait == Some(wait) {
			return Ok(());
		}
		let planned_on = OperationProgress::in_view(operation, self.view);
		let write = self.store.write(move |tx| {
			if planned_on.is_current(tx)? {
				operation::record_step_wait(tx, &planned_on.operation, wait)?;
			}
			Ok(())
		});
		write.await
	}

	/// Stores the end of `operation`, and logs one that is short of its amount.
	pub async fn store_end(
		&self,
		operation: &OperationRecord,
		end: OperationEnd,
	) -> Result<(), DbError> {
		let planned_on = OperationProgress::in_view(operation, self.view);
		let write = self.store.write(move |tx| {
			let is_current = planned_on.is_current(tx)?;
			if is_current {
				operation::record_end(tx, &planned_on.operation, end)?;
			}
			Ok(is_current)
		});
		if write.await? && end != OperationEnd::Done {
			tracing::warn!(?end, "a coinage operation ends short of its amount");
		}
		Ok(())
	}
}
