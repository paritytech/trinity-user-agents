//! The plan callback of a start. It decides what the operation does, and then
//! writes what has to exist before the records do.

use rusqlite::Transaction;

use super::{
	Refusal, Request, StartError,
	spend_selection::{SpendSelection, select_for_spend},
};
use crate::{
	coinage::{
		ChainParams, Snapshot,
		ledger::{self, AssetRecord},
		operation::{self, OpKey, Retry},
		planning::{Destination, LARGEST_LOAD, Plan, PlanInput, PlannedTransaction, plan},
		record_params::RecordParams,
		registration::{Admission, RecordAssets, RegisterError, register},
		tokens::count_tokens_for_new_operation,
	},
	durable::{DeferredSubmission, DomainId, DurableTxId},
	store::DbError,
};

/// What the plan callback hands to the registration callback.
pub struct PreparedStart {
	plan: Plan,
	/// The assets of each transaction of the plan, in its order.
	assets: Vec<RecordAssets>,
	admission: Admission,
	/// The coins an export hands out.
	exported: Vec<AssetRecord>,
}

impl PreparedStart {
	/// One submission per transaction, left for C2 to build.
	pub fn submissions(&self, retry: Retry) -> Vec<DeferredSubmission> {
		let submission = |planned: &PlannedTransaction| {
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
	) -> Result<Vec<AssetRecord>, Refusal> {
		let records: Vec<(DurableTxId, RecordAssets)> =
			ids.iter().copied().zip(self.assets).collect();
		register(tx, domain, operation, self.admission, &records)??;
		if !self.exported.is_empty() {
			operation::record_exported(tx, operation, &self.exported)?;
		}
		Ok(self.exported)
	}
}

/// Step 1 of a start. It plans `request` on the state of `tx`, and writes the
/// planned outputs, an import's secrets and an export's marks.
pub fn prepare(
	tx: &Transaction<'_>,
	operation: &OpKey,
	request: &Request,
	now: u64,
	params: &ChainParams,
) -> Result<PreparedStart, Refusal> {
	let view = ledger::snapshot(tx)?;
	let (input, plan) = plan_request(request, &view, now, params)?;
	let assets = allocate_assets(tx, &plan)?;
	let exported = find_exported(&input, &plan, &assets, &view);
	mark_exported(tx, &exported)?;
	if let PlanInput::Import { coins, .. } = &input {
		ledger::store_peer_secrets(tx, operation, coins)?;
	}
	Ok(PreparedStart { plan, assets, admission: required_admission(&input), exported })
}

/// What `request` asks to do, and the transactions that do it. Refuses a request
/// that has none, and one that needs more unload tokens than are free.
fn plan_request(
	request: &Request,
	view: &Snapshot,
	now: u64,
	params: &ChainParams,
) -> Result<(PlanInput, Plan), StartError> {
	check_load_amount(request)?;
	let input = choose_input(request, view, now, params)?;
	let plan = plan(&input, view, params);
	if plan.is_empty() {
		return Err(StartError::Nothing);
	}
	if plan.tokens_needed() > count_tokens_for_new_operation(now, view, params) {
		return Err(StartError::NoUnloadToken);
	}
	Ok((input, plan))
}

/// Refuses a top-up above [`LARGEST_LOAD`], before it is divided into entries.
fn check_load_amount(request: &Request) -> Result<(), StartError> {
	match request {
		Request::Given(PlanInput::Load { amount, .. }) if *amount > LARGEST_LOAD => {
			Err(StartError::AmountTooLarge { amount: *amount, largest: LARGEST_LOAD })
		},
		Request::Given(_) | Request::Select(_) => Ok(()),
	}
}

/// What `request` asks to do. For [`Request::Select`] B3 chooses the inputs.
fn choose_input(
	request: &Request,
	view: &Snapshot,
	now: u64,
	params: &ChainParams,
) -> Result<PlanInput, StartError> {
	let spend = match request {
		Request::Given(input) => return Ok(input.clone()),
		Request::Select(spend) => spend,
	};
	match select_for_spend(spend, view, now, params)? {
		SpendSelection::Selected(selection) => Ok(PlanInput::Spend { selection, to: spend.to }),
		SpendSelection::AwaitsConfirmation { available } => {
			Err(StartError::InsufficientFunds { available })
		},
	}
}

/// Allocates a fresh asset for each output of `plan`, and returns the assets of
/// its transactions.
fn allocate_assets(tx: &Transaction<'_>, plan: &Plan) -> Result<Vec<RecordAssets>, DbError> {
	let mut assets = Vec::with_capacity(plan.transactions.len());
	for planned in &plan.transactions {
		let mut outputs = Vec::with_capacity(planned.outputs.len());
		for output in &planned.outputs {
			outputs.extend(ledger::allocate(tx, output.purse, output.kind, &[output.exponent])?);
		}
		assets.push(RecordAssets { inputs: planned.inputs.clone(), outputs });
	}
	Ok(assets)
}

/// The coins that an export hands to its payee: those in shape already, then
/// those its transactions create for the payee. None for any other operation.
fn find_exported(
	input: &PlanInput,
	plan: &Plan,
	assets: &[RecordAssets],
	view: &Snapshot,
) -> Vec<AssetRecord> {
	if !matches!(input, PlanInput::Spend { to: Destination::Export(_), .. }) {
		return Vec::new();
	}
	let in_shape = plan.handed_out.iter().filter_map(|coin| view.asset(coin)).copied();
	let planned = plan.transactions.iter().flat_map(|planned| &planned.outputs);
	let allocated = assets.iter().flat_map(|assets| &assets.outputs);
	let minted = planned.zip(allocated).filter(|(output, _)| output.delivered);
	let minted = minted
		.map(|(output, asset)| AssetRecord { asset: *asset, exponent: output.exponent });
	in_shape.chain(minted).collect()
}

/// Writes the uncommitted marks of an export's coins, so that no other
/// operation selects them.
fn mark_exported(tx: &Transaction<'_>, exported: &[AssetRecord]) -> Result<(), Refusal> {
	let coins: Vec<_> = exported.iter().map(|record| record.asset).collect();
	ledger::mark_disclosed(tx, &coins)?.map_err(|coin| RegisterError::InputTaken(coin).into())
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
