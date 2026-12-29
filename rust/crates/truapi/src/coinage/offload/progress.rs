//! Runs the phases of the offloads that are open.

use super::{Offload, OffloadPlanner, Phase};
use crate::{
	coinage::{
		classification::WalletFacts,
		ledger,
		operation::{OpKey, OpKind, OperationEnd, OperationRecord, StepWait},
		planning::{Destination, PlanInput},
		start::StartContext,
		step_runner::StepRunner,
		tokens::{UnloadQuota, next_period_start},
	},
	store::{Db, DbError},
};

/// Runs the next phase of the offload `key`, and returns it. None when `key` names no
/// offload. Its caller runs the first phase right after [`begin`](super::begin), so that the
/// payment does not wait for the next block.
pub async fn advance(
	context: &StartContext<'_>,
	store: &Db,
	key: &OpKey,
	now: u64,
) -> Result<Option<Phase>, DbError> {
	let view = store.read(ledger::snapshot).await?;
	let Some(operation) = view.operation(key) else { return Ok(None) };
	run_next_phase(&StepRunner { context, store, view: &view, now }, operation).await
}

/// Runs the next phase of every open offload that does not wait for a later time.
pub async fn resume_due(runner: &StepRunner<'_>) -> Result<(), DbError> {
	for operation in runner.view.operations() {
		run_next_phase(runner, operation).await?;
	}
	Ok(())
}

/// Plans the next phase of the offload `operation` and carries it out. Returns the phase, which
/// is the stored end or the stored wait when nothing runs now. None for another operation, and
/// for one whose stored arguments do not decode.
pub async fn run_next_phase(
	runner: &StepRunner<'_>,
	operation: &OperationRecord,
) -> Result<Option<Phase>, DbError> {
	if operation.kind != OpKind::Offload {
		return Ok(None);
	}
	if let Some(end) = operation.end {
		return Ok(Some(end.into()));
	}
	if let Some(until) = find_running_wait(operation, runner.now) {
		return Ok(Some(Phase::Wait(StepWait::Until(until))));
	}
	let Some(offload) = operation.arguments_as::<Offload>() else {
		tracing::warn!(key = ?operation.key, "the arguments of an external payment do not decode");
		return Ok(None);
	};
	let phase = plan_next_phase(runner, &operation.key, &offload).await;
	carry_out(runner, operation, &offload, &phase).await?;
	Ok(Some(phase))
}

/// The time that `operation` waits for, if it is after `now`. The offload is not planned
/// before that, although a ring that fills up can make its entries usable earlier. One that
/// was cancelled does not wait.
fn find_running_wait(operation: &OperationRecord, now: u64) -> Option<u64> {
	operation
		.waits_until()
		.filter(|until| *until > now && !operation.cancel_requested)
}

/// The next phase of `offload`. Without a free token the offload would wait for the next
/// token period, up to a day. So a number that shows none is read once more before that.
async fn plan_next_phase(runner: &StepRunner<'_>, key: &OpKey, offload: &Offload) -> Phase {
	let StartContext { quota_tracker, params, .. } = runner.context;
	let plan = |quota: Option<&UnloadQuota>| {
		let facts = WalletFacts { view: runner.view, quota, now: runner.now, params };
		OffloadPlanner { facts, key, offload }.next_phase()
	};
	let known_quota = quota_tracker.known_quota(runner.now, params);
	match (plan(known_quota.as_ref()), known_quota) {
		(Phase::AwaitToken, Some(outdated)) => {
			let new_quota = quota_tracker.read_again(&outdated).await;
			plan(Some(&new_quota))
		},
		(phase, _) => phase,
	}
}

/// Starts the transactions of `phase`, or stores its wait or its end. The transactions of
/// each phase are retried for one token period.
async fn carry_out(
	runner: &StepRunner<'_>,
	operation: &OperationRecord,
	offload: &Offload,
	phase: &Phase,
) -> Result<(), DbError> {
	let params = runner.context.params;
	let deadline = runner.now + params.token_period().as_secs();
	match phase {
		Phase::PayOut(selection) => {
			let to = Destination::External(offload.to);
			let input = PlanInput::Spend { selection: selection.clone(), to };
			runner.start_transactions(operation, input, deadline).await
		},
		Phase::Recycle(coins) => {
			let input = PlanInput::Recycle { coins: coins.clone(), into: offload.from };
			runner.start_transactions(operation, input, deadline).await
		},
		Phase::Wait(wait) => runner.store_wait(operation, *wait).await,
		Phase::AwaitToken => {
			let next_period = next_period_start(runner.now, params);
			runner.store_wait(operation, StepWait::Until(next_period)).await
		},
		Phase::AwaitResult => Ok(()),
		Phase::Done => runner.store_end(operation, OperationEnd::Done).await,
		Phase::Failed => runner.store_end(operation, OperationEnd::Failed).await,
		Phase::Cancelled => runner.store_end(operation, OperationEnd::Cancelled).await,
	}
}
