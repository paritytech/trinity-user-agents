//! E3 · Operation start: an operation from request to registration.
//!
//! Selection, the token count and planning run in the plan callback, inside
//! the registration's store transaction, so selection reads exactly the
//! state the registration commits against (invariant 1). The registration
//! callback then writes C1's rows with the records' identities. Nothing is
//! built here: C2's rebuild policy builds every attempt later.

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
	Asset, ChainParams, CoinSecret, Exponent, Initiator, PurseId, Snapshot,
	ledger::AssetRecord,
	namespace::{InvalidEntropy, coin_key},
	operation::{self, Begun, OpKey, OpKind, OperationError, Retry},
	planning::{Destination, PlanInput},
	registration::{coinage_domain, registry_domain},
};
use crate::durable::{DomainId, DurableRequest, DurableTxEngine, DurableTxId};

/// What to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
	/// B3 chooses the inputs.
	Select(SpendRequest),
	/// The caller chose: a sweep, an offload phase, a claim, a load, the
	/// registry.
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
	/// Who asked, for held-back spending; none for a rebalance.
	pub initiator: Option<Initiator>,
	/// The user confirmed spending held-back value.
	pub confirmed: bool,
}

/// A coin an export hands to its payee.
#[derive(Clone, Debug, PartialEq, Eq)]
#[derive(uniffi::Record)]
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
	/// The parameters of the last runtime check that passed.
	pub params: &'a ChainParams,
	/// The recovery phrase's entropy, which derives an export's coin keys.
	pub entropy: &'a [u8],
}

/// A new operation, recorded in B4 in the same store transaction that
/// registers its records.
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
/// transaction, so a start that is refused records no operation; finds the
/// operation instead when `key` already names it (B4 `begin`).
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

/// What one start does, on its own so that the plan callback can own it.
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
	/// The plan callback: records a new operation, then prepares the step.
	fn plan(&self, tx: &Transaction<'_>) -> Result<PreparedStart, Refusal> {
		if let Some(operation) = &self.new_operation {
			begin_operation(tx, &self.key, operation)?;
		}
		prepare(tx, &self.key, &self.request, self.now, &self.params)
	}
}

/// Registers the records of `step`. The keys of an export's coins are derived
/// before the commit, so an export is never recorded without them.
async fn register_step(
	context: &StartContext<'_>,
	step: Step,
) -> Result<StartOutcome, StartError> {
	let (domain, key) = (serving_domain(&step.request), step.key.clone());
	let entropy = Zeroizing::new(context.entropy.to_vec());
	let prepared: Arc<Mutex<Option<PreparedStart>>> = Arc::default();
	let request = deferred_request(step, domain.clone(), prepared.clone());
	let registered = context.engine.execute_with(request, move |tx, ids| {
		let prepared = prepared.lock().expect("no holder of the plan panics").take();
		let prepared = prepared.expect("the plan callback runs before this one");
		let exported = prepared.register(tx, &domain, &key, ids)?;
		exported_coins(&entropy, &exported).map_err(Refusal::from)
	});
	match registered.await.map_err(Refusal::from) {
		Ok((records, exported)) => Ok(StartOutcome::New(Registered { records, exported })),
		Err(Refusal::Existing) => Ok(StartOutcome::Existing),
		Err(Refusal::Failed(error)) => Err(error),
	}
}

/// The request whose plan callback plans `step` and leaves the result in
/// `prepared`.
fn deferred_request(
	step: Step,
	domain: DomainId,
	prepared: Arc<Mutex<Option<PreparedStart>>>,
) -> DurableRequest<Refusal> {
	let group = step.key.group();
	DurableRequest::deferred_in(domain, Some(group), move |tx| {
		let planned = step.plan(tx)?;
		let submissions = planned.submissions(step.retry);
		*prepared.lock().expect("no holder of the plan panics") = Some(planned);
		Ok(submissions)
	})
}

/// The domain that serves the transactions of `request`.
fn serving_domain(request: &Request) -> DomainId {
	match request {
		Request::Given(PlanInput::RegisterInstallation(_)) => registry_domain(),
		Request::Given(_) | Request::Select(_) => coinage_domain(),
	}
}

/// Records the new operation `key`, or refuses when the key is known.
fn begin_operation(
	tx: &Transaction<'_>,
	key: &OpKey,
	operation: &NewOperation,
) -> Result<(), Refusal> {
	match operation::begin(tx, key, operation.kind, &operation.arguments)? {
		Ok(Begun::New) => Ok(()),
		Ok(Begun::Existing) => Err(Refusal::Existing),
		Err(OperationError::KeyReused) => Err(StartError::KeyReused.into()),
		Err(error @ (OperationError::NotCancellable | OperationError::UnknownOperation)) => {
			unreachable!("beginning an operation cancels and reads none: {error}")
		},
	}
}

/// Whether `request` needs the user's confirmation before it starts: its
/// initiator's setting is `AfterConfirmation`, it is not confirmed, and only
/// held-back value covers it (A4).
pub fn needs_confirmation(
	view: &Snapshot,
	request: &Request,
	now: u64,
	params: &ChainParams,
) -> bool {
	let Request::Select(spend) = request else { return false };
	let selection = select_for_spend(spend, view, now, params);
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
