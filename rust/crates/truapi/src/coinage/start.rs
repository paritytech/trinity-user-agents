//! The start of an operation: from a request to registered transactions.
//!
//! One store transaction selects the inputs, plans the transactions and registers
//! them. So selection reads exactly the state that the registration changes, and a
//! start that is refused writes nothing. Nothing is built here. The submission policy
//! builds each transaction later.

mod prepare;
mod refusal;
mod spend_selection;

pub use refusal::StartError;

use std::sync::{Arc, Mutex};

use rusqlite::Transaction;
use zeroize::Zeroizing;

use self::{
	prepare::{PreparedStart, prepare},
	refusal::Refusal,
	spend_selection::{SpendSelection, select_for_spend},
};
use super::{
	Asset, ChainParams, CoinSecret, Exponent, PurseId,
	classification::WalletFacts,
	ledger::AssetRecord,
	namespace::{InvalidEntropy, coin_key},
	operation::{self, Begun, OpKey, OpKind, OperationError, Retry},
	planning::{Destination, PlanInput},
	registration::coinage_domain,
	selection::SpendKind,
	tokens::{UnloadQuota, UnloadQuotaTracker},
};
use crate::durable::{DurableRequest, DurableTxEngine, DurableTxId};

/// What to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
	/// A spend whose inputs the start selects.
	Select(SpendRequest),
	/// An operation whose inputs the caller has chosen.
	Given(PlanInput),
}

/// A spend of an amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpendRequest {
	/// The purse, already resolved.
	pub from: PurseId,
	/// How many cents.
	pub amount: u64,
	/// Where they go.
	pub to: Destination,
	/// Who asked for the spend, or what it is for. The policy decides by it whether the
	/// spend may take held-back value.
	pub kind: SpendKind,
	/// Whether the user confirmed spending held-back value.
	pub confirmed: bool,
}

/// A coin an export hands to its payee.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ExportedCoin {
	/// The coin's account.
	pub account: [u8; 32],
	/// The secret controlling it.
	pub secret: CoinSecret,
	/// Its denomination.
	pub exponent: Exponent,
}

/// A started operation's records, and for an export its coins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registered {
	/// The records, in plan order.
	pub records: Vec<DurableTxId>,
	/// For an export, the coins handed to the payee.
	pub exported: Vec<ExportedCoin>,
}

/// What starting an operation runs on.
pub struct StartContext<'a> {
	/// The durability layer the records are registered with.
	pub engine: &'a Arc<DurableTxEngine>,
	/// Knows how many unload tokens are free.
	pub quota_tracker: &'a UnloadQuotaTracker,
	/// The parameters of the last runtime check that passed.
	pub params: &'a ChainParams,
	/// The recovery phrase's entropy, which derives an export's coin keys.
	pub entropy: &'a [u8],
}

/// A new operation, recorded in the store transaction that registers its records.
#[derive(Clone)]
pub struct NewOperation {
	/// What it does.
	pub kind: OpKind,
	/// The SCALE encoding of the arguments it was started with.
	pub arguments: Vec<u8>,
}

/// What [`begin_and_start`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartOutcome {
	/// The key was new: the operation is recorded and its records registered.
	New(Registered),
	/// The key names an operation with the same kind and arguments; nothing
	/// was written.
	Existing,
}

/// Starts `request` as a further step of the operation `key`, which is
/// already recorded, whose records retry by `retry`.
pub async fn start(
	context: &StartContext<'_>,
	key: &OpKey,
	retry: Retry,
	request: Request,
	now: u64,
) -> Result<Registered, StartError> {
	let params = context.params.clone();
	let step = Step { key: key.clone(), new_operation: None, retry, request, now, params };
	match register_step(context, step).await? {
		StartOutcome::New(registered) => Ok(registered),
		StartOutcome::Existing => unreachable!("only a start of a new operation looks for one"),
	}
}

/// Records the operation `key` and starts `request` as it, in one store
/// transaction, so a start that is refused records no operation. Finds the
/// operation instead when `key` already names it.
pub async fn begin_and_start(
	context: &StartContext<'_>,
	key: &OpKey,
	operation: NewOperation,
	retry: Retry,
	request: Request,
	now: u64,
) -> Result<StartOutcome, StartError> {
	let params = context.params.clone();
	let new_operation = Some(operation);
	let step = Step { key: key.clone(), new_operation, retry, request, now, params };
	register_step(context, step).await
}

/// What one start does. It owns everything, because the store transaction runs on
/// another thread.
#[derive(Clone)]
struct Step {
	key: OpKey,
	/// Set when the start also records the operation.
	new_operation: Option<NewOperation>,
	retry: Retry,
	request: Request,
	now: u64,
	params: ChainParams,
}

impl Step {
	/// Records a new operation, then prepares the step.
	fn record_and_prepare(
		&self,
		tx: &Transaction<'_>,
		quota: Option<&UnloadQuota>,
	) -> Result<PreparedStart, Refusal> {
		if let Some(operation) = &self.new_operation {
			begin_operation(tx, &self.key, operation)?;
		}
		prepare(tx, self, quota)
	}
}

/// Registers the records of `step`.
///
/// The kept unload quota can show fewer free tokens than there are. So a start with too
/// few tokens is refused only after the quota was read once more.
async fn register_step(context: &StartContext<'_>, step: Step) -> Result<StartOutcome, StartError> {
	let StartContext { quota_tracker, params, .. } = context;
	let kept_quota = quota_tracker.current_quota(step.now, params).await;
	let outcome = register_with_quota(context, step.clone(), kept_quota).await;
	if !matches!(outcome, Err(StartError::NoUnloadToken)) {
		return outcome;
	}
	let new_quota = quota_tracker.read_again(step.now, params).await;
	register_with_quota(context, step, new_quota).await
}

/// Registers the records of `step`, whose unloads the free tokens of `quota` have to
/// cover. The keys of an export's coins are derived before the commit, so an export is
/// never recorded without them.
async fn register_with_quota(
	context: &StartContext<'_>,
	step: Step,
	quota: Option<UnloadQuota>,
) -> Result<StartOutcome, StartError> {
	let key = step.key.clone();
	let entropy = Zeroizing::new(context.entropy.to_vec());
	let prepared: Arc<Mutex<Option<PreparedStart>>> = Arc::default();
	let request = plan_in_registration(step, quota, prepared.clone());
	let registered = context.engine.execute_with(request, move |tx, ids| {
		let prepared = prepared.lock().expect("no holder of the plan panics").take();
		let prepared = prepared.expect("the request is planned before its records exist");
		let exported = prepared.register(tx, &key, ids)?;
		exported_coins(&entropy, &exported).map_err(Refusal::from)
	});
	match registered.await.map_err(Refusal::from) {
		Ok((records, exported)) => Ok(StartOutcome::New(Registered { records, exported })),
		Err(Refusal::Existing) => Ok(StartOutcome::Existing),
		Err(Refusal::Failed(error)) => Err(error),
	}
}

/// A request that plans `step` inside the store transaction of its registration. What
/// the plan prepared is left in `prepared`, for the part of the start that runs in the
/// same store transaction once the records exist.
fn plan_in_registration(
	step: Step,
	quota: Option<UnloadQuota>,
	prepared: Arc<Mutex<Option<PreparedStart>>>,
) -> DurableRequest<Refusal> {
	let group = step.key.group();
	DurableRequest::deferred_in(coinage_domain(), Some(group), move |tx| {
		let planned = step.record_and_prepare(tx, quota.as_ref())?;
		let submissions = planned.submissions(step.retry);
		*prepared.lock().expect("no holder of the plan panics") = Some(planned);
		Ok(submissions)
	})
}

/// Records the new operation `key`, or refuses when the key is known.
fn begin_operation(
	tx: &Transaction<'_>,
	key: &OpKey,
	operation: &NewOperation,
) -> Result<(), Refusal> {
	match operation::begin(tx, key, operation.kind, &operation.arguments) {
		Ok(Begun::New) => Ok(()),
		Ok(Begun::Existing) => Err(Refusal::Existing),
		Err(OperationError::KeyReused) => Err(StartError::KeyReused.into()),
		Err(OperationError::Db(error)) => Err(error.into()),
		Err(error @ (OperationError::NotCancellable | OperationError::UnknownOperation)) => {
			unreachable!("beginning an operation cancels and reads none: {error}")
		},
	}
}

/// Whether the user has to confirm `request` before it starts. That is so when only
/// held-back value covers it, the policy allows that after a confirmation, and there is
/// none yet.
///
/// When the quota among `facts` shows too few free tokens, the answer is no, because a
/// confirmation would not help. The kept quota can be out of date, and the start reads
/// it again before it refuses. So the caller has to read it again too before it relies
/// on that answer.
pub fn needs_confirmation(facts: WalletFacts<'_>, request: &Request) -> bool {
	let Request::Select(spend) = request else { return false };
	let selection = select_for_spend(spend, facts);
	matches!(selection, Ok(SpendSelection::AwaitsConfirmation { .. }))
}

/// The coins of an export with their secrets, derived from the seed.
pub fn exported_coins(
	entropy: &[u8],
	coins: &[AssetRecord],
) -> Result<Vec<ExportedCoin>, InvalidEntropy> {
	coins.iter().map(|coin| exported_coin(entropy, coin)).collect()
}

fn exported_coin(entropy: &[u8], coin: &AssetRecord) -> Result<ExportedCoin, InvalidEntropy> {
	let Asset::Coin { purse, installation, index } = coin.asset else {
		unreachable!("an export hands out coins of this layer, not {:?}", coin.asset)
	};
	let (secret, account) = coin_key(entropy, purse, installation, index)?;
	Ok(ExportedCoin { account, secret, exponent: coin.exponent })
}

#[cfg(test)]
mod tests;
