//! The `coinage` domain's rebuild policy: when a transaction is built, waits, is
//! built again and ends (invariants 3 and 5).
//!
//! Only this policy retries. A transaction it gives up stays failed until the
//! user, the product or the next app start begins the work again.

mod build;
mod decision;
mod input_state;
mod load;
mod retries;
mod round;
mod token_choice;

use std::{collections::HashMap, sync::Arc};

use futures::future::join_all;

use self::{
	build::{PlannedBuild, PlannedUnload, run_builds},
	decision::{Decision, is_cancelled},
	retries::is_retried,
	round::Round,
	token_choice::{TokenAssignment, assign_tokens},
};
use super::CoinageDeps;
use crate::{
	coinage::{ledger, record_params::RecordParams},
	durable::{
		DeferredDurableTx, DurableTxEntry, DurableTxId, GiveUpReason, PolicyError, PolicyParams,
		Preparation, SubmissionPolicy, VerdictFailureKind, WaitCondition,
	},
};

/// Builds the layer's transactions.
pub struct CoinagePolicy(Arc<CoinageDeps>);

impl CoinagePolicy {
	/// A policy over `deps`.
	pub fn new(deps: Arc<CoinageDeps>) -> Self {
		Self(deps)
	}
}

#[async_trait::async_trait]
impl SubmissionPolicy for CoinagePolicy {
	fn can_retry(
		&self,
		_: &DurableTxEntry,
		params: &PolicyParams,
		failure: VerdictFailureKind,
	) -> bool {
		let now = (self.0.clock)();
		RecordParams::from_params(params)
			.is_some_and(|params| is_retried(params.retry, failure, now))
	}

	/// Decides every transaction of `batch` first. Then picks the unload tokens one
	/// after the other, so that no two builds take the same one, and builds side by
	/// side. A transaction that is not built keeps waiting.
	async fn prepare(
		&self,
		batch: &[DeferredDurableTx],
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError> {
		let mut answers: HashMap<DurableTxId, Preparation> =
			batch.iter().map(|waiting| (waiting.id, ask_again())).collect();
		let Some(round) = Round::open(&self.0).await? else { return Ok(answers) };
		let mut decided = decide_batch(&round, batch).await;
		let unloads = core::mem::take(&mut decided.unloads);
		let TokenAssignment { paid, without_token } =
			assign_tokens(unloads, &round, &*self.0.personhood).await;
		for unload in &without_token {
			decided.add(unload.record, round.decide_without_token(unload));
		}
		decided.builds.extend(paid);
		answers.extend(decided.settled);
		let built = run_builds(decided.builds, &round).await;
		answers.extend(self.end_cancelled(built).await?);
		Ok(answers)
	}
}

impl CoinagePolicy {
	/// The answers `built`, in which each transaction ends whose operation was
	/// cancelled since the round began. The proofs of a build take long enough for
	/// that.
	async fn end_cancelled(
		&self,
		mut built: HashMap<DurableTxId, Preparation>,
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError> {
		if built.is_empty() {
			return Ok(built);
		}
		let view = self.0.store.read(ledger::snapshot).await.map_err(policy_error)?;
		for (record, answer) in &mut built {
			let facts = view.registrations().record(*record);
			if facts.is_some_and(|facts| is_cancelled(facts, &view)) {
				*answer = Preparation::GiveUp(GiveUpReason::default());
			}
		}
		Ok(built)
	}
}

/// The decisions about a batch, by what has to be done.
#[derive(Default)]
struct DecidedBatch {
	/// The transactions that end or wait.
	settled: Vec<(DurableTxId, Preparation)>,
	builds: Vec<PlannedBuild>,
	/// The unloads that a token has to be picked for.
	unloads: Vec<PlannedUnload>,
}

impl DecidedBatch {
	/// Files `decision` about `record` under what has to be done.
	fn add(&mut self, record: DurableTxId, decision: Decision) {
		match decision {
			Decision::GiveUp => {
				self.settled.push((record, Preparation::GiveUp(GiveUpReason::default())));
			},
			Decision::Wait(condition) => {
				self.settled.push((record, Preparation::Wait(condition)));
			},
			Decision::Build(planned) => self.builds.push(*planned),
			Decision::Unload(planned) => self.unloads.push(*planned),
		}
	}
}

/// Decides each transaction of `batch` from itself, all at the same time.
async fn decide_batch(round: &Round, batch: &[DeferredDurableTx]) -> DecidedBatch {
	let decisions = join_all(batch.iter().map(|waiting| round.decide(waiting))).await;
	let mut decided = DecidedBatch::default();
	for (waiting, decision) in batch.iter().zip(decisions) {
		decided.add(waiting.id, decision);
	}
	decided
}

/// The answer that leaves a transaction waiting, to be asked about again.
fn ask_again() -> Preparation {
	Preparation::Wait(WaitCondition::AskAgain)
}

fn policy_error(error: impl core::fmt::Display) -> PolicyError {
	PolicyError { reason: error.to_string() }
}
