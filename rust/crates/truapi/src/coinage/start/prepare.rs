//! The first part of a start's store transaction. [`prepare_start`] decides what the
//! step does, and writes what has to exist before its transactions do.
//! [`PreparedStart::write_rows`] writes the rest once they have identities.

use rusqlite::Transaction;

use super::{
	OperationStep, StartError, StartRequest,
	spend_selection::{SpendSelection, select_for_spend},
};
use crate::{
	coinage::{
		Asset, Snapshot,
		classification::WalletFacts,
		ledger::{self, AssetRecord},
		operation::{self, OpKey, Retry},
		planning::{
			Destination, LARGEST_TOP_UP_CENTS, OutputValue, Plan, PlanInput, PlannedTransaction,
			plan,
		},
		record_params::{Call, RecordParams},
		registration::{Admission, RecordAssets, coinage_domain, register},
		tokens::UnloadQuota,
	},
	durable::{DeferredSubmission, DurableTxId},
	store::DbError,
};

/// A step whose transactions are planned and have an asset for each output. They are not
/// registered yet.
pub struct PreparedStart {
	transactions: Vec<AllocatedTransaction>,
	admission: Admission,
	/// The coins that an export hands out.
	exported: Vec<AssetRecord>,
}

/// A [`PlannedTransaction`] whose outputs are fresh assets now and no longer only values.
/// Once it has an identity, its inputs and outputs are stored as [`RecordAssets`].
struct AllocatedTransaction {
	call: Call,
	inputs: Vec<Asset>,
	outputs: Vec<AllocatedOutput>,
}

/// A fresh asset, and what it will carry.
struct AllocatedOutput {
	asset: Asset,
	value: OutputValue,
}

impl PreparedStart {
	/// One submission per transaction, for the submission policy to build.
	pub fn submissions(&self, retry: Retry) -> Vec<DeferredSubmission> {
		let submission = |transaction: &AllocatedTransaction| {
			let params = RecordParams::unbuilt(transaction.call, retry);
			DeferredSubmission::independent(params.to_params())
		};
		self.transactions.iter().map(submission).collect()
	}

	/// Writes the inputs and outputs of the transactions, which have the identities `ids`
	/// now, and the coins of an export. Returns those coins.
	pub fn write_rows(
		self,
		tx: &Transaction<'_>,
		operation: &OpKey,
		ids: &[DurableTxId],
	) -> Result<Vec<AssetRecord>, StartError> {
		let assets = self.transactions.into_iter().map(AllocatedTransaction::into_assets);
		let records: Vec<(DurableTxId, RecordAssets)> = ids.iter().copied().zip(assets).collect();
		register(tx, &coinage_domain(), operation, self.admission, &records)?;
		if !self.exported.is_empty() {
			operation::record_exported(tx, operation, &self.exported)?;
		}
		Ok(self.exported)
	}
}

impl AllocatedTransaction {
	/// Allocates a fresh asset for each output of `planned`.
	fn allocate(tx: &Transaction<'_>, planned: PlannedTransaction) -> Result<Self, DbError> {
		let mut outputs = Vec::with_capacity(planned.outputs.len());
		for output in planned.outputs {
			let exponent = output.value.exponent();
			let assets = ledger::allocate(tx, output.purse, output.kind, &[exponent])?;
			let value = output.value;
			outputs.extend(assets.into_iter().map(|asset| AllocatedOutput { asset, value }));
		}
		Ok(Self { call: planned.call, inputs: planned.inputs, outputs })
	}

	/// The coins that it delivers, which leaves out the change.
	fn delivered_assets(&self) -> impl Iterator<Item = AssetRecord> {
		self.outputs.iter().filter_map(|output| {
			let exponent = output.value.delivered_exponent()?;
			Some(AssetRecord { asset: output.asset, exponent })
		})
	}

	fn into_assets(self) -> RecordAssets {
		let outputs = self.outputs.into_iter().map(|output| output.asset).collect();
		RecordAssets { inputs: self.inputs, outputs }
	}
}

/// Decides what `step` does on the state of `tx`. Then allocates its outputs, stores the
/// secrets of an import and marks the coins of an export.
pub fn prepare_start(
	tx: &Transaction<'_>,
	step: &OperationStep,
	quota: Option<&UnloadQuota>,
) -> Result<PreparedStart, StartError> {
	let view = ledger::snapshot(tx)?;
	let facts = WalletFacts { view: &view, quota, now: step.now, params: &step.params };
	let input = choose_plan_input(&step.request, facts)?;
	let Plan { transactions, coins_exported_as_is } = plan_within_limits(&input, facts)?;
	let transactions = transactions
		.into_iter()
		.map(|planned| AllocatedTransaction::allocate(tx, planned))
		.collect::<Result<Vec<_>, _>>()?;
	let exported = if is_export(&input) {
		find_exported_coins(&coins_exported_as_is, &transactions, &view)
	} else {
		Vec::new()
	};
	mark_exported(tx, &exported)?;
	if let PlanInput::Import { coins, .. } = &input {
		ledger::store_peer_secrets(tx, &step.key, coins)?;
	}
	Ok(PreparedStart { transactions, admission: required_admission(&input), exported })
}

/// What `request` asks to do, with the inputs selected if the caller has not chosen them.
fn choose_plan_input(
	request: &StartRequest,
	facts: WalletFacts<'_>,
) -> Result<PlanInput, StartError> {
	let spend = match request {
		StartRequest::InputsChosen(input) => return Ok(input.clone()),
		StartRequest::SelectInputs(spend) => spend,
	};
	match select_for_spend(spend, facts)? {
		SpendSelection::Selected(selection) => {
			Ok(PlanInput::Spend { selection, to: spend.to.into() })
		},
		SpendSelection::AwaitsConfirmation => Err(StartError::NeedsConfirmation),
	}
}

/// The plan of `input`. Refuses one that is too large, has nothing to do, or needs more
/// unload tokens than are free.
fn plan_within_limits(input: &PlanInput, facts: WalletFacts<'_>) -> Result<Plan, StartError> {
	check_top_up_amount(input)?;
	let plan = plan(input, facts.view, facts.params);
	if plan.is_empty() {
		return Err(StartError::EmptyRequest);
	}
	check_free_tokens(&plan, facts)?;
	Ok(plan)
}

/// Refuses a top-up above [`LARGEST_TOP_UP_CENTS`], before it is divided into entries.
fn check_top_up_amount(input: &PlanInput) -> Result<(), StartError> {
	match input {
		PlanInput::TopUp { amount, .. } if *amount > LARGEST_TOP_UP_CENTS => {
			Err(StartError::AmountTooLarge { amount: *amount, largest: LARGEST_TOP_UP_CENTS })
		},
		PlanInput::TopUp { .. } |
		PlanInput::Spend { .. } |
		PlanInput::Import { .. } |
		PlanInput::Reclaim { .. } |
		PlanInput::Recycle { .. } => Ok(()),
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

fn is_export(input: &PlanInput) -> bool {
	matches!(input, PlanInput::Spend { to: Destination::Export, .. })
}

/// The coins that an export hands to its payee: those of `coins_as_is`, then those that
/// `transactions` create for the payee.
fn find_exported_coins(
	coins_as_is: &[Asset],
	transactions: &[AllocatedTransaction],
	view: &Snapshot,
) -> Vec<AssetRecord> {
	let as_is = coins_as_is.iter().filter_map(|coin| view.asset(coin)).copied();
	let created = transactions.iter().flat_map(AllocatedTransaction::delivered_assets);
	as_is.chain(created).collect()
}

/// Writes the uncommitted disclosure marks of an export's coins, so that no other
/// operation selects them.
fn mark_exported(tx: &Transaction<'_>, exported: &[AssetRecord]) -> Result<(), StartError> {
	let coins: Vec<Asset> = exported.iter().map(|record| record.asset).collect();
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
		PlanInput::TopUp { .. } |
		PlanInput::Recycle { .. } => Admission::Ordinary,
	}
}
