//! Begins top-ups and runs the steps of those that are open.

use parity_scale_codec::Encode;

use super::{
	TopUp, TopUpLoads,
	step::{TopUpStep, plan_step},
};
use crate::{
	chain::StorageWatchError,
	coinage::{
		ChainParams, Snapshot,
		chain::CoinageChain,
		ledger,
		operation::{
			self, Begun, OpKey, OpKind, OperationEnd, OperationError, OperationRecord, Retry,
			StepWait,
		},
		planning::PlanInput,
		start::{Request, StartContext, StartError, check_load_amount, start},
	},
	store::{Db, DbError},
};

/// Records the top-up `key`, which starts no step after `deadline`, in Unix seconds.
/// Finds it when `key` already names the same one. That one keeps its own deadline.
pub async fn begin(
	store: &Db,
	key: &OpKey,
	top_up: &TopUp,
	deadline: u64,
) -> Result<Begun, StartError> {
	check_load_amount(top_up.amount)?;
	let (key, arguments) = (key.clone(), top_up.encode());
	let begun = store.write(move |tx| {
		let begun = operation::begin(tx, &key, OpKind::TopUp, &arguments)?;
		if begun == Ok(Begun::New) {
			operation::record_deadline(tx, &key, deadline)?;
		}
		Ok(begun)
	});
	begun.await?.map_err(|error| match error {
		OperationError::KeyReused => StartError::KeyReused,
		OperationError::NotCancellable | OperationError::UnknownOperation => {
			unreachable!("beginning an operation cancels and reads none: {error}")
		},
	})
}

/// Runs the next step of every open top-up.
pub async fn resume_due(
	context: &StartContext<'_>,
	store: &Db,
	chain: &dyn CoinageChain,
	now: u64,
) -> Result<(), DbError> {
	let view = store.read(ledger::snapshot).await?;
	let top_ups = view.operations().filter(|operation| operation.kind == OpKind::TopUp);
	for operation in top_ups.filter(|operation| operation.end.is_none()) {
		TopUpRun { context, store, chain, operation, view: &view, now }
			.advance()
			.await?;
	}
	Ok(())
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
	let operation = view.operation(key).filter(|operation| operation.end.is_none());
	let Some(operation) = operation else { return Ok(()) };
	TopUpRun { context, store, chain, operation, view: &view, now }.advance().await
}

/// One run of an open top-up.
struct TopUpRun<'a> {
	context: &'a StartContext<'a>,
	store: &'a Db,
	chain: &'a dyn CoinageChain,
	operation: &'a OperationRecord,
	view: &'a Snapshot,
	now: u64,
}

impl TopUpRun<'_> {
	/// Ends the top-up or runs its next step. Nothing happens while a load is open,
	/// and while the account cannot be read.
	async fn advance(&self) -> Result<(), DbError> {
		let Some(top_up) = self.operation.arguments_as::<TopUp>() else { return Ok(()) };
		let loads = TopUpLoads::read(self.view, &self.operation.key);
		if loads.is_one_open {
			return Ok(());
		}
		if let Some(end) = find_end(self.operation, &top_up, loads, self.now) {
			return self.store_end(end).await;
		}
		let params = self.context.params;
		let Ok(funds) = read_funds(self.chain, top_up.from, params).await else { return Ok(()) };
		let waiting_until = self.waiting_until();
		match plan_step(top_up.amount, loads, funds, waiting_until, self.now, params) {
			TopUpStep::Load(value) => self.load(&top_up, value).await,
			TopUpStep::WaitForFunds(until) => self.store_wait(until).await,
			TopUpStep::KeepWaiting => Ok(()),
		}
	}

	/// The end of the wait that an earlier step stored.
	fn waiting_until(&self) -> Option<u64> {
		match self.operation.step_wait? {
			StepWait::Until(until) => Some(until),
			StepWait::NextRun => None,
		}
	}

	/// Registers the loads of `value` cents, which are retried until the top-up's
	/// deadline.
	async fn load(&self, top_up: &TopUp, value: u64) -> Result<(), DbError> {
		let key = self.operation.key.clone();
		let into = self.view.resolve_purse(top_up.into);
		let request = Request::Given(PlanInput::Load { from: top_up.from, amount: value, into });
		let retry = Retry::Until(self.operation.deadline.unwrap_or(self.now));
		match start(self.context, &key, retry, request, self.now).await {
			Ok(_) => self.store.write(move |tx| operation::clear_step_wait(tx, &key)).await,
			Err(StartError::Db(error)) => Err(error),
			Err(refusal) => {
				tracing::warn!(%refusal, "a load of a top-up did not start");
				Ok(())
			},
		}
	}

	async fn store_wait(&self, until: u64) -> Result<(), DbError> {
		let key = self.operation.key.clone();
		let wait = StepWait::Until(until);
		self.store.write(move |tx| operation::record_step_wait(tx, &key, wait)).await
	}

	async fn store_end(&self, end: OperationEnd) -> Result<(), DbError> {
		if end != OperationEnd::Done {
			tracing::warn!(?end, "a top-up ends short of its amount");
		}
		let key = self.operation.key.clone();
		self.store.write(move |tx| operation::record_end(tx, &key, end)).await
	}
}

/// How the top-up ended, once no load of it is open; none while another step can
/// follow. After the deadline no step starts, so that the account does not pay for a
/// top-up that its caller has written off.
fn find_end(
	operation: &OperationRecord,
	top_up: &TopUp,
	loads: TopUpLoads,
	now: u64,
) -> Option<OperationEnd> {
	let is_late = operation.deadline.is_none_or(|deadline| now > deadline);
	if loads.loaded >= top_up.amount {
		Some(OperationEnd::Done)
	} else if operation.cancel_requested {
		Some(OperationEnd::Cancelled)
	} else if loads.registered >= top_up.amount || is_late {
		Some(OperationEnd::Failed)
	} else {
		None
	}
}

/// What `account` holds of the external asset at the best block, in whole cents.
async fn read_funds(
	chain: &dyn CoinageChain,
	account: [u8; 32],
	params: &ChainParams,
) -> Result<u64, StorageWatchError> {
	let best = chain.heads().await?.best;
	let funds = chain.funds_at(best.hash, account).await?;
	let cents = funds.checked_div(params.instance().asset_unit).unwrap_or(0);
	Ok(u64::try_from(cents).unwrap_or(u64::MAX))
}
