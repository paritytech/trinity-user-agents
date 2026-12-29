//! Begins top-ups and runs the steps of those that are open.

use parity_scale_codec::Encode;
use rusqlite::Transaction;
use subxt::utils::AccountId32;

use super::{
	TopUp, TopUpLoads,
	step::{Funding, TopUpStep, plan_load},
};
use crate::{
	chain::StorageWatchError,
	coinage::{
		ChainParams,
		chain::CoinageChain,
		ledger,
		operation::{self, Begun, OpKey, OpKind, OperationEnd, OperationRecord, StepWait},
		planning::PlanInput,
		start::{StartContext, StartError, check_top_up_amount},
		step_runner::StepRunner,
	},
	store::{Db, DbError},
};

/// Records the top-up `key`, which starts no step after `deadline`, in Unix seconds. Finds it
/// when `key` already names the same one. That one keeps its own deadline.
pub async fn begin(
	store: &Db,
	key: &OpKey,
	top_up: &TopUp,
	deadline: u64,
) -> Result<Begun, StartError> {
	check_top_up_amount(top_up.amount)?;
	let (key, arguments) = (key.clone(), top_up.encode());
	let begin = move |tx: &Transaction<'_>| {
		let begun = operation::begin(tx, &key, OpKind::TopUp, &arguments)
			.map_err(StartError::from_refused_begin)?;
		if begun == Begun::New {
			operation::record_deadline(tx, &key, deadline)?;
		}
		Ok(begun)
	};
	store.write_interactive(begin).await
}

/// Runs the next step of the top-up `key`, unless it has ended. Its caller runs the first one
/// right after [`begin`], so that the top-up does not wait for the next block.
pub async fn advance(
	context: &StartContext<'_>,
	chain: &dyn CoinageChain,
	key: &OpKey,
	now: u64,
) -> Result<(), DbError> {
	let view = context.store.read(ledger::snapshot).await?;
	let mut open_top_ups = view.open_operations(OpKind::TopUp);
	let Some(operation) = open_top_ups.find(|operation| operation.key == *key) else {
		return Ok(());
	};
	run_next_step(&StepRunner { context, view: &view, now }, chain, operation).await
}

/// Runs the next step of every open top-up. `chain` is read for the accounts that pay.
pub async fn resume_due(runner: &StepRunner<'_>, chain: &dyn CoinageChain) -> Result<(), DbError> {
	for operation in runner.view.open_operations(OpKind::TopUp) {
		run_next_step(runner, chain, operation).await?;
	}
	Ok(())
}

/// Plans the next step of the open top-up `operation` and carries it out.
async fn run_next_step(
	runner: &StepRunner<'_>,
	chain: &dyn CoinageChain,
	operation: &OperationRecord,
) -> Result<(), DbError> {
	// `begin` stores both with every top-up.
	let (Some(top_up), Some(deadline)) = (operation.arguments_as::<TopUp>(), operation.deadline)
	else {
		tracing::warn!(key = ?operation.key, "a top-up has no deadline, or its arguments do not decode");
		return Ok(());
	};
	let is_past_deadline = runner.now > deadline;
	match plan_next_step(runner, chain, operation, &top_up, is_past_deadline).await {
		Some(TopUpStep::Load(amount)) => {
			let into = runner.view.resolve_purse(top_up.into);
			let input = PlanInput::TopUp { from: top_up.from, amount, into };
			runner.start_transactions(operation, input, deadline).await
		},
		Some(TopUpStep::WaitForFunds(until)) => {
			runner.store_wait(operation, StepWait::Until(until)).await
		},
		Some(TopUpStep::End(end)) => runner.store_end(operation, end).await,
		None => Ok(()),
	}
}

/// The next step of `top_up`. None while a load is open, and while the account that pays cannot
/// be read.
async fn plan_next_step(
	runner: &StepRunner<'_>,
	chain: &dyn CoinageChain,
	operation: &OperationRecord,
	top_up: &TopUp,
	is_past_deadline: bool,
) -> Option<TopUpStep> {
	let (now, params) = (runner.now, runner.context.params);
	let loads = TopUpLoads::from_records(runner.view, &operation.key);
	if loads.is_one_open {
		return None;
	}
	if let Some(end) = find_end(top_up, loads, operation, is_past_deadline) {
		return Some(TopUpStep::End(end));
	}
	let log = |error: &StorageWatchError| {
		tracing::debug!(%error, "the account that pays for a top-up could not be read");
	};
	let available = read_funds(chain, &top_up.from, params).await.inspect_err(log).ok()?;
	let funding = Funding { missing: top_up.amount.saturating_sub(loads.registered), available };
	Some(plan_load(funding, operation.waits_until(), now, params))
}

/// How the top-up ended, once no load of it is open. None while another step can follow.
///
/// No step starts after the deadline, so that the account does not pay for a top-up that its
/// caller has written off.
fn find_end(
	top_up: &TopUp,
	loads: TopUpLoads,
	operation: &OperationRecord,
	is_past_deadline: bool,
) -> Option<OperationEnd> {
	if loads.loaded >= top_up.amount {
		Some(OperationEnd::Done)
	} else if operation.cancel_requested {
		Some(OperationEnd::Cancelled)
	} else if loads.registered >= top_up.amount || is_past_deadline {
		Some(OperationEnd::Failed)
	} else {
		None
	}
}

/// What `account` holds of the external asset at the best block, in whole cents.
async fn read_funds(
	chain: &dyn CoinageChain,
	account: &AccountId32,
	params: &ChainParams,
) -> Result<u64, StorageWatchError> {
	let best = chain.heads().await?.best;
	let funds = chain.funds_at(best.hash, account.0).await?;
	Ok(u64::try_from(funds / params.asset_unit()).unwrap_or(u64::MAX))
}
