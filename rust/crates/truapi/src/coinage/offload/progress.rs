//! Runs the phases of the offloads that are open.

use super::{Offload, Phase, plan};
use crate::{
	coinage::{
		Snapshot, ledger,
		operation::{OpKey, OpKind, OperationEnd, OperationRecord, Retry, StepWait},
		planned_step::PlannedStep,
		planning::{Destination, PlanInput},
		start::{Request, StartContext, StartError, start},
	},
	store::{Db, DbError},
};

/// Plans the next phase of the offload `key` and carries it out: starts its
/// transactions through E3, or stores its wait or its end in B4. Nothing runs after
/// a stored end, which is the phase returned then.
pub async fn advance(
	context: &StartContext<'_>,
	store: &Db,
	key: &OpKey,
	offload: &Offload,
	now: u64,
) -> Result<Phase, DbError> {
	let view = store.read(ledger::snapshot).await?;
	run_next_phase(context, store, &view, key, offload, now).await
}

/// Plans the next phase of the offload `key` on `view` and carries it out, unless the
/// offload went on since.
pub async fn run_next_phase(
	context: &StartContext<'_>,
	store: &Db,
	view: &Snapshot,
	key: &OpKey,
	offload: &Offload,
	now: u64,
) -> Result<Phase, DbError> {
	let operation = view.operation(key);
	if let Some(end) = operation.and_then(|operation| operation.end) {
		return Ok(end.into());
	}
	let stored_wait = operation.and_then(|operation| operation.step_wait);
	let phase = plan(view, key, offload, now, context.params);
	let run = OffloadRun { context, store, step: PlannedStep::new(view, key), stored_wait, now };
	run.carry_out(&phase, offload).await?;
	Ok(phase)
}

/// Runs the next plan of every open offload (F2's step 3), also of one that waits for a
/// known time. A ring can fill up, and a token can become free, before that time.
/// Returns the offloads that did more than wait.
pub async fn resume_due(
	context: &StartContext<'_>,
	store: &Db,
	now: u64,
) -> Result<Vec<OpKey>, DbError> {
	let view = store.read(ledger::snapshot).await?;
	let mut advanced = Vec::new();
	for operation in view.operations().filter(|operation| is_open_offload(operation)) {
		let Some(offload) = operation.arguments_as::<Offload>() else { continue };
		let phase = advance(context, store, &operation.key, &offload, now).await?;
		if !matches!(phase, Phase::Wait(_) | Phase::AwaitResult) {
			advanced.push(operation.key.clone());
		}
	}
	Ok(advanced)
}

fn is_open_offload(operation: &OperationRecord) -> bool {
	operation.kind == OpKind::Offload && operation.end.is_none()
}

/// One run of an offload's plan.
struct OffloadRun<'a> {
	context: &'a StartContext<'a>,
	store: &'a Db,
	step: PlannedStep,
	/// The wait that the last plan stored.
	stored_wait: Option<StepWait>,
	now: u64,
}

impl OffloadRun<'_> {
	async fn carry_out(&self, phase: &Phase, offload: &Offload) -> Result<(), DbError> {
		match phase {
			Phase::Offboard(selection) => {
				let (selection, to) = (selection.clone(), Destination::External(offload.to));
				self.start_phase(PlanInput::Spend { selection, to }).await
			},
			Phase::Recycle(coins) => {
				let coins = coins.clone();
				self.start_phase(PlanInput::Recycle { coins, into: offload.from }).await
			},
			Phase::Wait(wait) => self.store_wait(*wait).await,
			Phase::AwaitResult => Ok(()),
			Phase::Done => self.step.store_end(self.store, OperationEnd::Done).await,
			Phase::Failed => self.step.store_end(self.store, OperationEnd::Failed).await,
			Phase::Cancelled => self.step.store_end(self.store, OperationEnd::Cancelled).await,
		}
	}

	/// Starts the transactions of a phase, which wait for one token period at most. When
	/// another run of the offload or another operation was first, the start is refused and
	/// changes nothing. The next run plans again.
	async fn start_phase(&self, input: PlanInput) -> Result<(), DbError> {
		let retry = Retry::Until(self.now + self.context.params.token_period().as_secs());
		let request = Request::Given(input);
		match start(self.context, &self.step, retry, request, self.now).await {
			Ok(_) => Ok(()),
			Err(StartError::Db(error)) => Err(error),
			Err(refusal) => {
				tracing::debug!(%refusal, "a phase of an external payment did not start");
				Ok(())
			},
		}
	}

	/// Stores `wait` unless it is stored already, because a plan runs at each block.
	async fn store_wait(&self, wait: StepWait) -> Result<(), DbError> {
		if self.stored_wait == Some(wait) {
			return Ok(());
		}
		self.step.store_wait(self.store, wait).await
	}
}
