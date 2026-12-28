//! [`PgasClaimPolicy`]: builds each claim when the engine submits it, in a
//! slot no other claim of this process has consumed.

mod recent_slots;

use std::{
	collections::{BTreeSet, HashMap},
	sync::Arc,
};

use parking_lot::Mutex;

use self::recent_slots::RecentSlots;
use super::{
	builder::{ClaimBuildError, PgasClaimBuilder},
	claim_extrinsic::{BuiltClaim, ClaimSlot},
	params::{ClaimParams, PgasClaimRetryLimit},
};
use crate::{
	durable::{
		DeferredDurableTx, DurableTxEntry, DurableTxId, GiveUpReason, PolicyError, PolicyParams,
		Preparation, SubmissionPolicy, VerdictFailureKind, WaitCondition,
	},
	unix_time::current_unix_secs,
};

/// Attempts after which a claim with a deadline is given up, so a refusal that
/// repeats cannot loop forever.
const MAX_ATTEMPTS: u32 = 5;

/// Builds PGAS claims: one fee-less `Pgas.claim_pgas` per claim, rebuilt with
/// a fresh slot after a refused or expired attempt.
pub struct PgasClaimPolicy {
	builder: Arc<dyn PgasClaimBuilder>,
	recent: Mutex<RecentSlots>,
}

/// One deferred claim with everything needed to build it.
struct PlannedClaim {
	id: DurableTxId,
	attempts: u32,
	params: ClaimParams,
}

impl PlannedClaim {
	/// Whether no further attempt of the claim is built at unix time `now`.
	fn has_reached_retry_limit(&self, now: u64) -> bool {
		match self.params.retry_limit {
			PgasClaimRetryLimit::Until(deadline) => {
				self.attempts >= MAX_ATTEMPTS || now >= deadline
			},
			PgasClaimRetryLimit::Indefinite => false,
		}
	}
}

/// What one claim of a batch came to.
enum PreparedClaim {
	/// Built and ready to submit. Its slot is consumed.
	Success(BuiltClaim),
	/// Never to be built.
	GiveUp,
	/// Not built for now. The engine asks about it again, until its deadline if it has
	/// one.
	Retry,
}

impl PreparedClaim {
	/// The engine's answer for the claim.
	fn into_answer(self) -> Preparation {
		match self {
			Self::Success(built) => Preparation::Ready { extrinsic: built.extrinsic, params: None },
			Self::GiveUp => Preparation::GiveUp(GiveUpReason::default()),
			Self::Retry => Preparation::Wait(WaitCondition::AskAgain),
		}
	}
}

impl PgasClaimPolicy {
	/// A policy building claims through `builder`.
	pub fn new(builder: Arc<dyn PgasClaimBuilder>) -> Self {
		Self { builder, recent: Mutex::default() }
	}

	/// What `claim` comes to at unix time `now`, built in a slot `excluded`
	/// does not list.
	async fn prepare_claim(
		&self,
		claim: &PlannedClaim,
		excluded: &BTreeSet<ClaimSlot>,
		now: u64,
	) -> PreparedClaim {
		if claim.has_reached_retry_limit(now) {
			return PreparedClaim::GiveUp;
		}
		match self.builder.build_claim(claim.params.target, excluded).await {
			Ok(built) => PreparedClaim::Success(built),
			Err(error) => unbuilt_claim(claim, &error),
		}
	}

	/// Consumes `slot` at unix time `now`, so no later claim of this batch or
	/// of the batches that follow is built in it.
	fn consume_slot(&self, excluded: &mut BTreeSet<ClaimSlot>, slot: ClaimSlot, now: u64) {
		excluded.insert(slot);
		self.recent.lock().consume(slot, now);
	}
}

#[async_trait::async_trait]
impl SubmissionPolicy for PgasClaimPolicy {
	/// A refused or expired attempt is built again in a fresh slot. A failed
	/// dispatch ends a claim with a deadline, because the pallet refused the
	/// claim itself. A claim without one is built again after that too.
	fn can_retry(
		&self,
		_: &DurableTxEntry,
		params: &PolicyParams,
		failure: VerdictFailureKind,
	) -> bool {
		match failure {
			VerdictFailureKind::Rejected | VerdictFailureKind::Expired => true,
			VerdictFailureKind::DispatchFailed => is_indefinite(params),
		}
	}

	/// Builds the claims one after another, so each one's slot is consumed
	/// before the next is built.
	async fn prepare(
		&self,
		batch: &[DeferredDurableTx],
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError> {
		let now = current_unix_secs();
		let mut excluded = self.recent.lock().consumed_slots(now);
		let (planned, undecodable) = planned_claims(batch);
		let mut answers: HashMap<DurableTxId, Preparation> = undecodable
			.into_iter()
			.map(|id| (id, Preparation::GiveUp(GiveUpReason::default())))
			.collect();
		for claim in planned {
			let prepared = self.prepare_claim(&claim, &excluded, now).await;
			if let PreparedClaim::Success(built) = &prepared {
				self.consume_slot(&mut excluded, built.slot, now);
			}
			answers.insert(claim.id, prepared.into_answer());
		}
		Ok(answers)
	}
}

/// Whether the claim stored with `params` is tried without a limit.
fn is_indefinite(params: &PolicyParams) -> bool {
	ClaimParams::try_from(params)
		.is_ok_and(|params| params.retry_limit == PgasClaimRetryLimit::Indefinite)
}

/// What `claim` comes to when it could not be built for `error`. A lost session
/// or a transient failure is retried, which ends at the claim's deadline. A
/// person who cannot claim today ends a claim with a deadline at once, and a
/// claim without one waits.
fn unbuilt_claim(claim: &PlannedClaim, error: &ClaimBuildError) -> PreparedClaim {
	tracing::warn!(id = claim.id.0, %error, "PGAS claim not built");
	let is_retried = match error {
		ClaimBuildError::NoSession | ClaimBuildError::Transient(_) => true,
		ClaimBuildError::NoPersonhood | ClaimBuildError::NoFreeSlot { .. } => {
			claim.params.retry_limit == PgasClaimRetryLimit::Indefinite
		},
	};
	if is_retried { PreparedClaim::Retry } else { PreparedClaim::GiveUp }
}

/// The claims of `batch` whose params decode, and the ids of the rows whose
/// params do not. Only registration writes these params, so a row that does
/// not decode can never be built.
fn planned_claims(batch: &[DeferredDurableTx]) -> (Vec<PlannedClaim>, Vec<DurableTxId>) {
	use itertools::Itertools;
	batch.iter().map(planned_claim).partition_result()
}

/// `deferred` as a claim, or its id when its params do not decode.
fn planned_claim(deferred: &DeferredDurableTx) -> Result<PlannedClaim, DurableTxId> {
	ClaimParams::try_from(&deferred.plan.params)
		.map(|params| PlannedClaim { id: deferred.id, attempts: deferred.attempts, params })
		.map_err(|_| deferred.id)
}

#[cfg(test)]
mod tests;
