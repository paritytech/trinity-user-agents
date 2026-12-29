//! The start of an operation: from a request to registered transactions.
//!
//! [`start_new_operation`] records an operation and starts it. [`start_next_step`]
//! starts more transactions of an operation that is recorded already.
//!
//! One store transaction selects the inputs, plans the transactions and registers
//! them. So selection reads exactly the state that the registration changes, and a
//! start that is refused writes nothing. Nothing is built here. The submission policy
//! builds each transaction later.

mod export;
mod prepare;
mod registration;
mod spend_selection;
mod start_error;

pub use export::ExportedCoin;
pub use prepare::check_top_up_amount;
pub use start_error::StartError;

use std::sync::Arc;

use self::{
	registration::register_step,
	spend_selection::{SpendSelection, select_for_spend},
};
use super::{
	ChainParams, PurseId,
	classification::WalletFacts,
	operation::{OpKey, OpKind, Retry},
	operation_progress::OperationProgress,
	planning::{Destination, PlanInput},
	selection::SpendKind,
	tokens::UnloadQuotaTracker,
};
use crate::{
	durable::{DurableTxEngine, DurableTxId},
	store::Db,
};

/// What to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartRequest {
	/// A spend whose inputs the start selects.
	SelectInputs(SpendRequest),
	/// An operation whose inputs the caller has chosen.
	InputsChosen(PlanInput),
}

/// A spend of an amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpendRequest {
	/// The purse that pays. It is open.
	pub from: PurseId,
	/// How many cents.
	pub amount: u64,
	/// Where they go.
	pub to: SpendDestination,
	/// Who asked for the spend, or what it is for. The policy decides by it whether the
	/// spend may take held-back value.
	pub kind: SpendKind,
	/// Whether the user confirmed that the spend takes held-back value.
	pub held_back_confirmed: bool,
}

/// Where a spend goes whose inputs the start selects. A payment to an external account
/// is not among them, because it takes only entries, which its caller chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpendDestination {
	/// Fresh accounts of this purse.
	Purse(PurseId),
	/// Fresh accounts of the paying purse, whose secrets are handed out.
	Export,
}

impl From<SpendDestination> for Destination {
	fn from(destination: SpendDestination) -> Self {
		match destination {
			SpendDestination::Purse(purse) => Self::Purse(purse),
			SpendDestination::Export => Self::Export,
		}
	}
}

/// What a start registered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartedOperation {
	/// The transactions, in the order of the plan.
	pub transactions: Vec<DurableTxId>,
	/// The coins that an export hands to its payee.
	pub exported: Vec<ExportedCoin>,
}

/// What starting an operation runs on.
pub struct StartContext<'a> {
	/// The shared store.
	pub store: &'a Db,
	/// The durability layer the transactions are registered with.
	pub engine: &'a Arc<DurableTxEngine>,
	/// Knows how many unload tokens are free.
	pub quota_tracker: &'a UnloadQuotaTracker,
	/// The parameters of the last runtime check that passed.
	pub params: &'a ChainParams,
	/// The recovery phrase's entropy, which derives an export's coin keys.
	pub entropy: &'a [u8],
}

/// A new operation, recorded in the store transaction that registers its transactions.
#[derive(Clone)]
pub struct NewOperation {
	/// What it does.
	pub kind: OpKind,
	/// The SCALE encoding of the arguments it was started with.
	pub arguments: Vec<u8>,
}

/// What [`start_new_operation`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartOutcome {
	/// The key was new: the operation is recorded and its transactions registered.
	New(StartedOperation),
	/// The key names an operation with the same kind and arguments; nothing
	/// was written.
	Existing,
}

/// Records the operation `key` and starts `request` as its first step, in one store
/// transaction, so a start that is refused records no operation. Finds the
/// operation instead when `key` already names it. Its transactions retry by `retry`.
pub async fn start_new_operation(
	context: &StartContext<'_>,
	key: &OpKey,
	operation: NewOperation,
	retry: Retry,
	request: StartRequest,
	now: u64,
) -> Result<StartOutcome, StartError> {
	let params = context.params.clone();
	let origin = StepOrigin::New { key: key.clone(), operation };
	let step = OperationStep { origin, retry, request, now, params };
	register_step(context, step).await
}

/// Starts `request` as the next step of an operation that is recorded already, and ends the
/// stored wait of the operation. `planned_on` says how far the operation had got when the step
/// was planned. Its transactions retry by `retry`.
///
/// Refuses with [`StartError::StepOutdated`] when something happened to the operation since
/// the step was planned.
pub async fn start_next_step(
	context: &StartContext<'_>,
	planned_on: &OperationProgress,
	retry: Retry,
	request: StartRequest,
	now: u64,
) -> Result<StartedOperation, StartError> {
	let params = context.params.clone();
	let origin = StepOrigin::Next(planned_on.clone());
	let step = OperationStep { origin, retry, request, now, params };
	match register_step(context, step).await? {
		StartOutcome::New(started) => Ok(started),
		StartOutcome::Existing => {
			unreachable!("only the start of a new operation answers that the operation exists")
		},
	}
}

/// The operation that a start belongs to.
#[derive(Clone)]
enum StepOrigin {
	/// The start records it.
	New { key: OpKey, operation: NewOperation },
	/// It is recorded already. The step was planned when it had got this far.
	Next(OperationProgress),
}

impl StepOrigin {
	fn key(&self) -> &OpKey {
		match self {
			Self::New { key, .. } => key,
			Self::Next(planned_on) => planned_on.operation(),
		}
	}
}

/// What one start does. It owns everything, because the store transaction runs on
/// another thread.
#[derive(Clone)]
struct OperationStep {
	origin: StepOrigin,
	retry: Retry,
	request: StartRequest,
	now: u64,
	params: ChainParams,
}

/// Whether the user has to confirm `request` before it starts. That is so when only
/// held-back value covers it, the policy allows that after a confirmation, and there is
/// none yet.
///
/// The answer is for `facts` only. The start decides again on the state that it
/// changes, and can still answer [`StartError::NeedsConfirmation`], for example because
/// another payment took a coin meanwhile.
pub fn needs_confirmation(facts: WalletFacts<'_>, request: &StartRequest) -> bool {
	let StartRequest::SelectInputs(spend) = request else { return false };
	let selection = select_for_spend(spend, facts);
	matches!(selection, Ok(SpendSelection::AwaitsConfirmation))
}

#[cfg(test)]
mod tests;
