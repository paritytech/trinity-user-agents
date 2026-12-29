//! Begins top-ups and runs the steps of those that are open.

use parity_scale_codec::Encode;
use rusqlite::Transaction;
use subxt::utils::AccountId32;

use super::{
	TopUp, TopUpLoads,
	step::{TopUpStep, plan_step},
};
use crate::{
	chain::StorageWatchError,
	coinage::{
		ChainParams,
		chain::CoinageChain,
		ledger,
		operation::{self, Begun, OpKey, OpKind, OperationEnd, OperationRecord, StepWait},
		planned_step::StepRunner,
		planning::PlanInput,
		start::{StartContext, StartError, check_top_up_amount},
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

/// Runs the next step of the top-up `key`. Its caller runs the first one right after
/// [`begin`], so that the top-up does not wait for the next block.
pub async fn advance(
	context: &StartContext<'_>,
	store: &Db,
	chain: &dyn CoinageChain,
	key: &OpKey,
	now: u64,
) -> Result<(), DbError> {
	let view = store.read(ledger::snapshot).await?;
	let Some(operation) = view.operation(key) else { return Ok(()) };
	run_next_step(&StepRunner { context, store, view: &view, now }, chain, operation).await
}

/// Runs the next step of every open top-up. `chain` is read for the accounts that pay.
pub async fn resume_due(runner: &StepRunner<'_>, chain: &dyn CoinageChain) -> Result<(), DbError> {
	for operation in runner.view.operations() {
		run_next_step(runner, chain, operation).await?;
	}
	Ok(())
}

/// Ends the top-up `operation` or runs its next step. Does nothing while a load is open or
/// the account cannot be read, after the end, and for another operation.
async fn run_next_step(
	runner: &StepRunner<'_>,
	chain: &dyn CoinageChain,
	operation: &OperationRecord,
) -> Result<(), DbError> {
	if operation.kind != OpKind::TopUp || operation.end.is_some() {
		return Ok(());
	}
	// `begin` stores both with every top-up.
	let (Some(top_up), Some(deadline)) = (operation.arguments_as::<TopUp>(), operation.deadline)
	else {
		return Ok(());
	};
	let (key, now, params) = (&operation.key, runner.now, runner.context.params);
	let loads = TopUpLoads::from_records(runner.view, key);
	if loads.is_one_open {
		return Ok(());
	}
	if let Some(end) = find_end(&top_up, loads, operation.cancel_requested, now > deadline) {
		return runner.store_end(key, end).await;
	}
	let Ok(funds) = read_funds(chain, &top_up.from, params).await else { return Ok(()) };
	let waiting_until = find_end_of_wait(operation);
	match plan_step(top_up.amount, loads, funds, waiting_until, now, params) {
		TopUpStep::Load(amount) => {
			let into = runner.view.resolve_purse(top_up.into);
			let input = PlanInput::TopUp { from: top_up.from, amount, into };
			runner.start_transactions(key, input, deadline).await
		},
		TopUpStep::WaitForFunds(until) => runner.store_wait(key, StepWait::Until(until)).await,
	}
}

/// How the top-up ended, once no load of it is open. None while another step can follow.
///
/// No step starts after the deadline, so that the account does not pay for a top-up that its
/// caller has written off.
fn find_end(
	top_up: &TopUp,
	loads: TopUpLoads,
	is_cancelled: bool,
	is_past_deadline: bool,
) -> Option<OperationEnd> {
	if loads.loaded >= top_up.amount {
		Some(OperationEnd::Done)
	} else if is_cancelled {
		Some(OperationEnd::Cancelled)
	} else if loads.registered >= top_up.amount || is_past_deadline {
		Some(OperationEnd::Failed)
	} else {
		None
	}
}

/// The end of the wait that an earlier step stored, in Unix seconds.
fn find_end_of_wait(operation: &OperationRecord) -> Option<u64> {
	match operation.step_wait? {
		StepWait::Until(until) => Some(until),
		StepWait::NextRun => None,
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
	let cents = funds.checked_div(params.instance().asset_unit).unwrap_or(0);
	Ok(u64::try_from(cents).unwrap_or(u64::MAX))
}
