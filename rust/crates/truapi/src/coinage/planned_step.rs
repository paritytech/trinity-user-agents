//! The steps of an operation that goes on over several blocks, such as an external payment
//! or a top-up.
//!
//! A run plans the next step on one read of the ledger, and carries it out in a later store
//! transaction. Two runs can overlap in between, for example the first step, which the
//! caller runs, and the one of a new block. The registration refuses a second transaction
//! that takes the same input. But a load has no input, and two unloads of one payment can
//! take different entries. So the store transaction itself checks with
//! [`PlannedStep::is_current`] that nothing happened to the operation since the step was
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

/// The next step of an operation, and what the operation had done when the step was planned.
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

	/// Whether nothing happened to the operation since the step was planned: no transaction
	/// was registered, no cancellation requested and no end stored.
	pub fn is_current(&self, conn: &Connection) -> Result<bool, DbError> {
		let operation = operation::read(conn, &self.operation)?;
		let registered = count_operation_records(conn, &self.operation)?;
		Ok(OperationProgress::new(operation.as_ref(), registered) == self.planned_on)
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
		operation: &OpKey,
		input: PlanInput,
		deadline: u64,
	) -> Result<(), DbError> {
		let step = PlannedStep::new(self.view, operation);
		let (retry, request) = (Retry::Until(deadline), StartRequest::InputsChosen(input));
		match start_next_step(self.context, &step, retry, request, self.now).await {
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
	pub async fn store_wait(&self, operation: &OpKey, wait: StepWait) -> Result<(), DbError> {
		let stored = self.view.operation(operation).and_then(|operation| operation.step_wait);
		if stored == Some(wait) {
			return Ok(());
		}
		let step = PlannedStep::new(self.view, operation);
		let write = self.store.write(move |tx| {
			if step.is_current(tx)? {
				operation::record_step_wait(tx, &step.operation, wait)?;
			}
			Ok(())
		});
		write.await
	}

	/// Stores the end of `operation`, and logs one that is short of its amount.
	pub async fn store_end(&self, operation: &OpKey, end: OperationEnd) -> Result<(), DbError> {
		let step = PlannedStep::new(self.view, operation);
		let write = self.store.write(move |tx| {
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
