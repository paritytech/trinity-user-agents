//! The plan callback of a start: it decides what the operation does, and writes
//! what has to exist before the records do.

use rusqlite::Transaction;

use super::{Refusal, Request};
use crate::{
	coinage::{
		Asset, ChainParams, CoinSecret, Exponent, HeldBackSpend, Initiator, PurseId, Snapshot,
		ledger,
		operation::{self, OpKey, Retry},
		planning::{Destination, Plan, PlanInput, Planned, coin_account, plan},
		policy::effective,
		record_params::RecordParams,
		registration::{Admission, RegisterError, Rows, register},
		selection::{Forms, SelectError, SelectRequest, Want, select},
		tokens::free_for_new,
	},
	durable::{DeferredSubmission, DomainId, DurableTxId},
	store::DbError,
};

/// What the plan callback hands to the registration callback.
pub struct Prepared {
	plan: Plan,
	/// The rows of each transaction of the plan, in its order.
	rows: Vec<Rows>,
	admission: Admission,
	/// The coins an export hands out, with their denominations.
	exported: Vec<(Asset, Exponent)>,
}

impl Prepared {
	/// One submission per transaction, left for C2 to build.
	pub fn submissions(&self, retry: Retry) -> Vec<DeferredSubmission> {
		let submission = |planned: &Planned| {
			DeferredSubmission::independent(RecordParams::unbuilt(planned.call, retry).to_params())
		};
		self.plan.transactions.iter().map(submission).collect()
	}

	/// Writes the rows of the records `ids`, and the coins of an export.
	/// Returns those coins.
	pub fn register(
		self,
		tx: &Transaction<'_>,
		domain: &DomainId,
		operation: &OpKey,
		ids: &[DurableTxId],
	) -> Result<Vec<(Asset, Exponent)>, Refusal> {
		let records: Vec<(DurableTxId, Rows)> = ids.iter().copied().zip(self.rows).collect();
		register(tx, domain, operation, self.admission, &records)??;
		if !self.exported.is_empty() {
			operation::record_exported(tx, operation, &self.exported)?;
		}
		Ok(self.exported)
	}
}

/// Step 1 of a start: chooses the inputs, plans, counts the tokens, and writes
/// the outputs, an import's secrets and an export's marks.
pub fn prepare(
	tx: &Transaction<'_>,
	operation: &OpKey,
	request: &Request,
	now: u64,
	params: &ChainParams,
) -> Result<Prepared, Refusal> {
	let view = ledger::snapshot(tx)?;
	let input = choose_input(request, &view, now, params)?;
	let plan = plan(&input, &view, params);
	if plan.is_empty() {
		return Err(Refusal::Nothing);
	}
	if plan.tokens_needed() > free_for_new(now, &view, params) {
		return Err(Refusal::NoUnloadToken);
	}
	let rows = allocate_rows(tx, &plan)?;
	let exported = find_exported(&input, &plan, &rows, &view);
	mark_exported(tx, &exported)?;
	if let PlanInput::Import { coins, .. } = &input {
		ledger::keep_secrets(tx, operation, &secrets_by_account(coins))?;
	}
	Ok(Prepared { plan, rows, admission: required_admission(&input), exported })
}

/// What `request` asks to do. For [`Request::Select`] B3 chooses the inputs,
/// and takes held-back value only when the rest does not cover the amount and
/// the policy allows it (A4).
fn choose_input(
	request: &Request,
	view: &Snapshot,
	now: u64,
	params: &ChainParams,
) -> Result<PlanInput, Refusal> {
	let (from, amount, to, initiator, confirmed) = match request {
		Request::Given(input) => return Ok(input.clone()),
		Request::Select { from, amount, to, initiator, confirmed } => {
			(*from, *amount, *to, *initiator, *confirmed)
		},
	};
	let ready_only = select_request(from, amount, initiator);
	let allowed = is_held_back_allowed(view, initiator, confirmed, params);
	let selection = match select(view, ready_only, now, params) {
		Err(SelectError::InsufficientFunds { .. }) if allowed => {
			select(view, SelectRequest { held_back: true, ..ready_only }, now, params)?
		},
		selected => selected?,
	};
	Ok(PlanInput::Spend { selection, to })
}

/// The selection of `amount` cents from the value that is not held back.
pub fn select_request(
	from: PurseId,
	amount: u64,
	initiator: Option<Initiator>,
) -> SelectRequest {
	SelectRequest {
		purse: from,
		want: Want::Amount(amount),
		forms: Forms::Any,
		initiator,
		held_back: false,
	}
}

fn is_held_back_allowed(
	view: &Snapshot,
	initiator: Option<Initiator>,
	confirmed: bool,
	params: &ChainParams,
) -> bool {
	let Some(initiator) = initiator else { return false };
	match effective(view.policy(), params).held_back_for(initiator) {
		HeldBackSpend::Always => true,
		HeldBackSpend::AfterConfirmation => confirmed,
		HeldBackSpend::Never => false,
	}
}

/// Allocates a fresh asset for each output of `plan`, and returns the rows of
/// its transactions.
fn allocate_rows(tx: &Transaction<'_>, plan: &Plan) -> Result<Vec<Rows>, DbError> {
	let mut rows = Vec::with_capacity(plan.transactions.len());
	for planned in &plan.transactions {
		let mut outputs = Vec::with_capacity(planned.outputs.len());
		for output in &planned.outputs {
			outputs.extend(ledger::allocate(tx, output.purse, output.kind, &[output.exponent])?);
		}
		rows.push(Rows { inputs: planned.inputs.clone(), outputs });
	}
	Ok(rows)
}

/// The coins that an export hands to its payee: those in shape already, then
/// those its transactions create for the payee. None for any other operation.
fn find_exported(
	input: &PlanInput,
	plan: &Plan,
	rows: &[Rows],
	view: &Snapshot,
) -> Vec<(Asset, Exponent)> {
	if !matches!(input, PlanInput::Spend { to: Destination::Export(_), .. }) {
		return Vec::new();
	}
	let in_shape = plan.handed_out.iter().filter_map(|coin| view.asset(coin));
	let planned = plan.transactions.iter().flat_map(|planned| &planned.outputs);
	let allocated = rows.iter().flat_map(|rows| &rows.outputs);
	let minted = planned.zip(allocated).filter(|(output, _)| output.delivered);
	in_shape
		.map(|record| (record.asset, record.exponent))
		.chain(minted.map(|(output, asset)| (*asset, output.exponent)))
		.collect()
}

/// Writes the uncommitted marks of an export's coins, so that no other
/// operation selects them.
fn mark_exported(tx: &Transaction<'_>, exported: &[(Asset, Exponent)]) -> Result<(), Refusal> {
	let coins: Vec<Asset> = exported.iter().map(|(coin, _)| *coin).collect();
	ledger::mark_disclosed(tx, &coins)?.map_err(|coin| RegisterError::InputTaken(coin).into())
}

/// The secrets of an import's coins, each with the account it controls.
fn secrets_by_account(coins: &[CoinSecret]) -> Vec<([u8; 32], CoinSecret)> {
	coins.iter().filter_map(|secret| Some((coin_account(secret)?, secret.clone()))).collect()
}

/// Which disclosed inputs the registration may take (C1 invariant 4).
fn required_admission(input: &PlanInput) -> Admission {
	match input {
		PlanInput::Import { .. } => Admission::Import,
		PlanInput::Reclaim { .. } => Admission::Reclaim,
		PlanInput::Spend { .. } |
		PlanInput::Load { .. } |
		PlanInput::Recycle { .. } |
		PlanInput::RegisterInstallation(_) => Admission::Ordinary,
	}
}
