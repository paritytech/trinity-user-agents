//! Registers one step of an operation with the durability layer.
//!
//! The durability layer calls back twice inside one store transaction. The first
//! callback prepares the step and says how many transactions it has. The second one
//! gets their identities and writes the ledger rows that name them.

use std::sync::Arc;

use parking_lot::Mutex;
use rusqlite::Transaction;
use zeroize::Zeroizing;

use super::{
	NewOperation, OperationStep, StartContext, StartError, StartOutcome, StartedOperation,
	StepOrigin,
	export::derive_exported_coins,
	prepare::{PreparedStart, prepare_start},
	start_error::Rollback,
};
use crate::{
	coinage::{
		operation::{self, Begun, OpKey},
		operation_progress::OperationProgress,
		registration::coinage_domain,
		tokens::UnloadQuota,
	},
	durable::DurableRequest,
};

/// Registers the transactions of `step`.
///
/// It does not wait for the chain as long as the last known unload quota is enough, and
/// also not while no quota is known. The transactions of a payment are then stored at
/// once, and the build of each unload reads the tokens itself. Only when the start would
/// be refused, and another quota could change that, it reads the quota and tries once
/// more.
pub async fn register_step(
	context: &StartContext<'_>,
	step: OperationStep,
) -> Result<StartOutcome, StartError> {
	let StartContext { quota_tracker, params, .. } = context;
	let known_quota = quota_tracker.known_quota(step.now, params);
	let outcome = register_with_quota(context, step.clone(), known_quota.clone()).await;
	let Err(refusal) = &outcome else { return outcome };
	match read_quota_if_it_could_help(context, step.now, known_quota, refusal).await {
		Some(new_quota) => register_with_quota(context, step, Some(new_quota)).await,
		None => outcome,
	}
}

/// Reads the quota after `refusal`, when another quota than `known_quota` could turn the
/// refusal into a success. None when it could not, or when the read failed.
async fn read_quota_if_it_could_help(
	context: &StartContext<'_>,
	now: u64,
	known_quota: Option<UnloadQuota>,
	refusal: &StartError,
) -> Option<UnloadQuota> {
	let StartContext { quota_tracker, params, .. } = context;
	match known_quota {
		// The known number of free tokens was too small. It may be out of date.
		Some(outdated) if refusal.is_for_too_few_tokens() => {
			Some(quota_tracker.read_again(&outdated).await)
		},
		// The value was too small. How much the user can spend depends on the number of
		// free tokens, which nobody knows yet.
		None if refusal.is_for_too_little_value() => quota_tracker.current_quota(now, params).await,
		// The tokens have nothing to do with the refusal.
		Some(_) | None => None,
	}
}

/// Registers the transactions of `step`, whose unloads the free tokens of `quota` have
/// to cover. The keys of an export's coins are derived before the commit, so an export
/// is never recorded without them.
async fn register_with_quota(
	context: &StartContext<'_>,
	step: OperationStep,
	quota: Option<UnloadQuota>,
) -> Result<StartOutcome, StartError> {
	let key = step.origin.key().clone();
	let entropy = Zeroizing::new(context.entropy.to_vec());
	let handover = PreparedStartHandover::default();
	let request = build_registration_request(step, quota, handover.clone());
	let registered = context.engine.execute_with(request, move |tx, ids| {
		let exported = handover.take().write_rows(tx, &key, ids)?;
		derive_exported_coins(&entropy, &exported).map_err(Rollback::from)
	});
	match registered.await.map_err(Rollback::from) {
		Ok((transactions, exported)) => {
			Ok(StartOutcome::New(StartedOperation { transactions, exported }))
		},
		Err(Rollback::OperationExists) => Ok(StartOutcome::Existing),
		Err(Rollback::Failed(error)) => Err(error),
	}
}

/// The request that prepares `step` in the first callback, and leaves the result in
/// `handover` for the second one.
fn build_registration_request(
	step: OperationStep,
	quota: Option<UnloadQuota>,
	handover: PreparedStartHandover,
) -> DurableRequest<Rollback> {
	let group = step.origin.key().group();
	DurableRequest::deferred_in(coinage_domain(), Some(group), move |tx| {
		match &step.origin {
			StepOrigin::New { key, operation } => record_new_operation(tx, key, operation)?,
			StepOrigin::Next(planned_on) => continue_operation(tx, planned_on)?,
		}
		let prepared = prepare_start(tx, &step, quota.as_ref())?;
		let submissions = prepared.submissions(step.retry);
		handover.put(prepared);
		Ok(submissions)
	})
}

/// Passes what the first callback of a registration prepared to the second one.
#[derive(Clone, Default)]
struct PreparedStartHandover(Arc<Mutex<Option<PreparedStart>>>);

impl PreparedStartHandover {
	fn put(&self, prepared: PreparedStart) {
		*self.0.lock() = Some(prepared);
	}

	fn take(&self) -> PreparedStart {
		self.0.lock().take().expect("the first callback runs before the second one")
	}
}

/// Records the operation `key`, or stops the start when the key is known.
fn record_new_operation(
	tx: &Transaction<'_>,
	key: &OpKey,
	operation: &NewOperation,
) -> Result<(), Rollback> {
	match operation::begin(tx, key, operation.kind, &operation.arguments) {
		Ok(Begun::New) => Ok(()),
		Ok(Begun::Existing) => Err(Rollback::OperationExists),
		Err(error) => Err(StartError::from_refused_begin(error).into()),
	}
}

/// Ends the stored wait of the operation, or stops the start when something happened to it
/// since the step was planned.
fn continue_operation(
	tx: &Transaction<'_>,
	planned_on: &OperationProgress,
) -> Result<(), Rollback> {
	if !planned_on.is_current(tx)? {
		return Err(StartError::StepOutdated.into());
	}
	Ok(operation::clear_step_wait(tx, planned_on.operation())?)
}
