//! The first half of a start's store transaction. It decides what the operation does,
//! and then writes what has to exist before the records do.

use rusqlite::Transaction;

use super::{
	Refusal, Request, StartError, Step,
	spend_selection::{SpendSelection, select_for_spend},
};
use crate::{
	coinage::{
		Snapshot,
		classification::WalletFacts,
		ledger::{self, AssetRecord},
		operation::{self, OpKey, Retry},
		planning::{Destination, LARGEST_LOAD, Plan, PlanInput, PlannedTransaction, plan},
		record_params::RecordParams,
		registration::{Admission, RecordAssets, coinage_domain, register},
		tokens::UnloadQuota,
	},
	durable::{DeferredSubmission, DurableTxId},
	store::DbError,
};

/// What the registration of the records needs from the first half of the start.
pub struct PreparedStart {
	plan: Plan,
	/// The assets of each transaction of the plan, in its order.
	assets: Vec<RecordAssets>,
	admission: Admission,
	/// The coins an export hands out.
	exported: Vec<AssetRecord>,
}

impl PreparedStart {
	/// One submission per transaction, for the submission policy to build.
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
		operation: &OpKey,
		ids: &[DurableTxId],
	) -> Result<Vec<AssetRecord>, Refusal> {
		let records: Vec<(DurableTxId, RecordAssets)> =
			ids.iter().copied().zip(self.assets).collect();
		register(tx, &coinage_domain(), operation, self.admission, &records)?;
		if !self.exported.is_empty() {
			operation::record_exported(tx, operation, &self.exported)?;
		}
		Ok(self.exported)
	}
}

/// Plans `step` on the state of `tx`. Writes the planned outputs, an import's secrets
/// and an export's disclosure marks.
pub fn prepare(
	tx: &Transaction<'_>,
	step: &Step,
	quota: Option<&UnloadQuota>,
) -> Result<PreparedStart, Refusal> {
	let view = ledger::snapshot(tx)?;
	let facts = WalletFacts { view: &view, quota, now: step.now, params: &step.params };
	let (input, plan) = plan_request(&step.request, facts)?;
	let assets = allocate_assets(tx, &plan)?;
	let exported = find_exported(&input, &plan, &assets, &view);
	mark_exported(tx, &exported)?;
	if let PlanInput::Import { coins, .. } = &input {
		ledger::store_peer_secrets(tx, &step.key, coins)?;
	}
	Ok(PreparedStart { plan, assets, admission: required_admission(&input), exported })
}

/// What `request` asks to do, and the plan that does it. Refuses a request that has
/// nothing to do, and one that needs more unload tokens than are free.
fn plan_request(
	request: &Request,
	facts: WalletFacts<'_>,
) -> Result<(PlanInput, Plan), StartError> {
	check_load_amount(request)?;
	let input = choose_input(request, facts)?;
	let plan = plan(&input, facts.view, facts.params);
	if plan.is_empty() {
		return Err(StartError::EmptyRequest);
	}
	check_free_tokens(&plan, facts)?;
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

/// Refuses `plan` when it needs more unload tokens than are free. While nobody knows how
/// many are free, it is accepted, and the build of each unload reads the tokens itself.
fn check_free_tokens(plan: &Plan, facts: WalletFacts<'_>) -> Result<(), StartError> {
	let Some(quota) = facts.quota else { return Ok(()) };
	if plan.tokens_needed() > quota.count_tokens_for_new_operation(facts.view) {
		return Err(StartError::NoUnloadToken);
	}
	Ok(())
}

/// What `request` asks to do, with the inputs selected if the caller has not chosen them.
fn choose_input(request: &Request, facts: WalletFacts<'_>) -> Result<PlanInput, StartError> {
	let spend = match request {
		Request::Given(input) => return Ok(input.clone()),
		Request::Select(spend) => spend,
	};
	match select_for_spend(spend, facts)? {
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
			let exponent = output.value.exponent();
			outputs.extend(ledger::allocate(tx, output.purse, output.kind, &[exponent])?);
		}
		assets.push(RecordAssets { inputs: planned.inputs.clone(), outputs });
	}
	Ok(assets)
}

/// The coins that an export hands to its payee: those it hands out as they are, then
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
	let handed_out = plan.handed_out.iter().filter_map(|coin| view.asset(coin)).copied();
	let planned = plan.transactions.iter().flat_map(|planned| &planned.outputs);
	let allocated = assets.iter().flat_map(|assets| &assets.outputs);
	let minted = planned.zip(allocated).filter_map(|(output, asset)| {
		let exponent = output.value.delivered_exponent()?;
		Some(AssetRecord { asset: *asset, exponent })
	});
	handed_out.chain(minted).collect()
}

/// Writes the uncommitted disclosure marks of an export's coins, so that no other
/// operation selects them.
fn mark_exported(tx: &Transaction<'_>, exported: &[AssetRecord]) -> Result<(), StartError> {
	let coins: Vec<_> = exported.iter().map(|record| record.asset).collect();
	Ok(ledger::mark_disclosed(tx, &coins)?)
}

/// Which inputs with a disclosure mark the registration may take. An import needs no
/// exception, also when this wallet handed the coin out itself: it names the coin as a
/// peer's, and only the layer's own coins have marks.
fn required_admission(input: &PlanInput) -> Admission {
	match input {
		PlanInput::Reclaim { .. } => Admission::Reclaim,
		PlanInput::Spend { .. } |
		PlanInput::Import { .. } |
		PlanInput::Load { .. } |
		PlanInput::Recycle { .. } => Admission::Ordinary,
	}
}
