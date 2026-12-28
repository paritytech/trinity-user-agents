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
	planning::{Destination, PlanInput},
	selection::SpendKind,
	tokens::UnloadQuotaTracker,
};
use crate::durable::{DurableTxEngine, DurableTxId};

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
	let new_operation = Some(operation);
	let step = OperationStep { key: key.clone(), new_operation, retry, request, now, params };
	register_step(context, step).await
}

/// Starts `request` as a further step of the operation `key`, which is recorded
/// already. Its transactions retry by `retry`.
pub async fn start_next_step(
	context: &StartContext<'_>,
	key: &OpKey,
	retry: Retry,
	request: StartRequest,
	now: u64,
) -> Result<StartedOperation, StartError> {
	let params = context.params.clone();
	let step = OperationStep { key: key.clone(), new_operation: None, retry, request, now, params };
	match register_step(context, step).await? {
		StartOutcome::New(started) => Ok(started),
		StartOutcome::Existing => {
			unreachable!("only the start of a new operation answers that the operation exists")
		},
	}
}

/// What one start does. It owns everything, because the store transaction runs on
/// another thread.
#[derive(Clone)]
struct OperationStep {
	key: OpKey,
	/// Set when the start also records the operation.
	new_operation: Option<NewOperation>,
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
