//! Runs the steps of the offloads that are open.

use super::{Offload, OffloadPlanner, OffloadStep};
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
	store::DbError,
};

/// Runs the next step of the offload `key`, unless it has ended. Its caller runs the first
/// step right after [`begin`](super::begin), so that the offload does not wait for the next
/// block.
pub async fn advance(context: &StartContext<'_>, key: &OpKey, now: u64) -> Result<(), DbError> {
	let view = context.store.read(ledger::snapshot).await?;
	let Some(operation) = view.open_operation(OpKind::Offload, key) else { return Ok(()) };
	run_next_step(&StepRunner { context, view: &view, now }, operation).await
}

/// Runs the next step of every open offload that does not wait for a later time.
pub async fn resume_due(runner: &StepRunner<'_>) -> Result<(), DbError> {
	for operation in runner.view.open_operations(OpKind::Offload) {
		run_next_step(runner, operation).await?;
	}
	Ok(())
}

/// Plans the next step of the open offload `operation` and carries it out.
///
/// Without a free token the offload would wait for the next token period, up to a day. So a
/// number that shows none is read once more before that.
pub async fn run_next_step(
	runner: &StepRunner<'_>,
	operation: &OperationRecord,
) -> Result<(), DbError> {
	if is_waiting(operation, runner.now) {
		return Ok(());
	}
	let Some(offload) = operation.arguments_as::<Offload>() else {
		tracing::warn!(key = ?operation.key, "the arguments of an offload do not decode");
		return Ok(());
	};
	let StartContext { quota_tracker, params, .. } = runner.context;
	let known_quota = quota_tracker.known_quota(runner.now, params);
	let step = plan_next_step(runner, &operation.key, &offload, known_quota.as_ref());
	match (step, known_quota) {
		(OffloadStep::AwaitToken, Some(outdated)) => {
			run_with_new_quota(runner, &operation.key, &offload, &outdated).await
		},
		(step, _) => carry_out(runner, operation, &offload, step).await,
	}
}

/// Reads the free tokens again, because `outdated` shows too few, and runs the next step with
/// the new number.
///
/// The read can take seconds, so the step is planned on the ledger from after it. An unload that
/// was built meanwhile would count twice on the old one: as one that still needs a token, and as
/// a used token of the new number.
async fn run_with_new_quota(
	runner: &StepRunner<'_>,
	key: &OpKey,
	offload: &Offload,
	outdated: &UnloadQuota,
) -> Result<(), DbError> {
	let StartContext { quota_tracker, store, .. } = runner.context;
	let new_quota = quota_tracker.read_again(outdated).await;
	let view = store.read(ledger::snapshot).await?;
	let Some(operation) = view.open_operation(OpKind::Offload, key) else { return Ok(()) };
	let runner = StepRunner { view: &view, ..*runner };
	let step = plan_next_step(&runner, key, offload, Some(&new_quota));
	carry_out(&runner, operation, offload, step).await
}

/// Whether `operation` waits for a time after `now`. The offload is not planned before that,
/// although a ring that fills up can make its entries usable earlier. One that was cancelled
/// does not wait.
fn is_waiting(operation: &OperationRecord, now: u64) -> bool {
	let waits_until = operation.waits_until().filter(|_| !operation.cancel_requested);
	waits_until.is_some_and(|until| until > now)
}

fn plan_next_step(
	runner: &StepRunner<'_>,
	key: &OpKey,
	offload: &Offload,
	quota: Option<&UnloadQuota>,
) -> OffloadStep {
	let params = runner.context.params;
	let facts = WalletFacts { view: runner.view, quota, now: runner.now, params };
	OffloadPlanner { facts, key, offload }.next_step()
}

/// Starts the transactions of `step`, or stores its wait or its end. The transactions of
/// each step are retried for one token period.
async fn carry_out(
	runner: &StepRunner<'_>,
	operation: &OperationRecord,
	offload: &Offload,
	step: OffloadStep,
) -> Result<(), DbError> {
	let params = runner.context.params;
	let deadline = runner.now + params.token_period().as_secs();
	match step {
		OffloadStep::PayOut(selection) => {
			let input = PlanInput::Spend { selection, to: Destination::External(offload.to) };
			runner.start_transactions(operation, input, deadline).await
		},
		OffloadStep::Recycle(coins) => {
			let input = PlanInput::Recycle { coins, into: offload.from };
			runner.start_transactions(operation, input, deadline).await
		},
		OffloadStep::Wait(wait) => runner.store_wait(operation, wait).await,
		OffloadStep::AwaitToken => {
			let next_period = next_period_start(runner.now, params);
			runner.store_wait(operation, StepWait::Until(next_period)).await
		},
		OffloadStep::AwaitResult => Ok(()),
		OffloadStep::Done => runner.store_end(operation, OperationEnd::Done).await,
		OffloadStep::Failed => runner.store_end(operation, OperationEnd::Failed).await,
		OffloadStep::Cancelled => runner.store_end(operation, OperationEnd::Cancelled).await,
	}
}
