//! Runs the phases of the offloads that are open.

use super::{Offload, Phase, plan};
use crate::{
	coinage::{
		Snapshot, ledger,
		operation::{self, OpKey, OpKind, OperationEnd, OperationRecord, Retry, StepWait},
		planning::{Destination, PlanInput},
		registration::RecordFacts,
		start::{Request, StartContext, StartError, start},
	},
	store::{Db, DbError},
};

/// Plans the next phase of the offload `key` and carries it out: starts its
/// transactions through E3, or stores its wait or its end in B4. Nothing runs after
/// a stored end.
pub async fn advance(
	context: &StartContext<'_>,
	store: &Db,
	key: &OpKey,
	offload: &Offload,
	now: u64,
) -> Result<Phase, DbError> {
	let view = store.read(ledger::snapshot).await?;
	let operation = view.operation(key);
	if operation.is_some_and(|operation| operation.end.is_some()) {
		return Ok(Phase::Done);
	}
	let stored_wait = operation.and_then(|operation| operation.step_wait);
	let phase = plan(&view, key, offload, now, context.params);
	let run = OffloadRun { context, store, key, stored_wait, now };
	run.carry_out(&phase, offload).await?;
	Ok(phase)
}

/// Runs the next plan of every open offload that is ready for one (F2's step 3).
/// Returns the offloads that did more than wait.
pub async fn resume_due(
	context: &StartContext<'_>,
	store: &Db,
	now: u64,
) -> Result<Vec<OpKey>, DbError> {
	let view = store.read(ledger::snapshot).await?;
	let mut advanced = Vec::new();
	for operation in view.operations() {
		if operation.kind != OpKind::Offload || !is_ready_for_plan(&view, operation, now) {
			continue;
		}
		let Some(offload) = operation.arguments_as::<Offload>() else { continue };
		let phase = advance(context, store, &operation.key, &offload, now).await?;
		if !matches!(phase, Phase::Wait(_)) {
			advanced.push(operation.key.clone());
		}
	}
	Ok(advanced)
}

/// Whether the next plan of an offload may run. The value that an unload delivers
/// counts only once its result is final, and a plan before that would pay it a
/// second time. A recycling needs no wait here, because the plan sees whether a
/// block shows its entries.
fn is_ready_for_plan(view: &Snapshot, operation: &OperationRecord, now: u64) -> bool {
	if operation.end.is_some() {
		return false;
	}
	let is_waiting = matches!(operation.step_wait, Some(StepWait::Until(until)) if until > now);
	let mut records = view.registrations().operation_records(&operation.key);
	(!is_waiting || operation.cancel_requested) && !records.any(is_open_unload)
}

/// Whether `facts` is an unload without a final result. A record whose call cannot
/// be read counts as one.
fn is_open_unload(facts: &RecordFacts) -> bool {
	let may_unload = facts.params().is_none_or(|params| params.call.is_unload());
	may_unload && !facts.has_failed() && !facts.has_finally_succeeded()
}

/// One run of an offload's plan.
struct OffloadRun<'a> {
	context: &'a StartContext<'a>,
	store: &'a Db,
	key: &'a OpKey,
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
			Phase::Done => self.store_end(OperationEnd::Done).await,
			Phase::Failed => self.store_end(OperationEnd::Failed).await,
			Phase::Cancelled => self.store_end(OperationEnd::Cancelled).await,
		}
	}

	/// Starts the transactions of a phase, which wait for one token period at most. A
	/// refused start changes nothing: another operation took an input since the plan,
	/// and the next run plans again.
	async fn start_phase(&self, input: PlanInput) -> Result<(), DbError> {
		let key = self.key.clone();
		self.store.write(move |tx| operation::clear_step_wait(tx, &key)).await?;
		let retry = Retry::Until(self.now + self.context.params.token_period().as_secs());
		match start(self.context, self.key, retry, Request::Given(input), self.now).await {
			Ok(_) => Ok(()),
			Err(StartError::Db(error)) => Err(error),
			Err(refusal) => {
				tracing::debug!(%refusal, "a phase of an external payment did not start");
				Ok(())
			},
		}
	}

	/// Stores `wait` unless it is stored already, because a plan can run at each block.
	async fn store_wait(&self, wait: StepWait) -> Result<(), DbError> {
		if self.stored_wait == Some(wait) {
			return Ok(());
		}
		let key = self.key.clone();
		self.store.write(move |tx| operation::record_step_wait(tx, &key, wait)).await
	}

	async fn store_end(&self, end: OperationEnd) -> Result<(), DbError> {
		if end != OperationEnd::Done {
			tracing::warn!(?end, "an external payment ends short of its amount");
		}
		let key = self.key.clone();
		self.store.write(move |tx| operation::record_end(tx, &key, end)).await
	}
}
