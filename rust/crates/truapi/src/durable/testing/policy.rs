//! [`ScriptedPolicy`]: a submission policy whose answers a test scripts.

use std::{
	collections::HashMap,
	sync::atomic::{AtomicU8, Ordering},
};

use futures::{
	channel::oneshot,
	future::{BoxFuture, pending, ready},
};
use parking_lot::Mutex;

use super::{extrinsic, insert_with_plan};
use crate::{
	chain::{EncodedExtrinsic, MortalExtrinsic},
	durable::{
		engine::{DeferredSubmission, DurableSubmission},
		model::{
			DeferredDurableTx, DomainId, DurableTxEntry, DurableTxId, PolicyParams, SubmissionPlan,
			VerdictFailureKind,
		},
		policy::{GiveUpReason, PolicyError, Preparation, SubmissionPolicy, WaitCondition},
	},
	store::Db,
};

/// A plan with `params`.
pub fn test_plan(params: Vec<u8>) -> SubmissionPlan {
	SubmissionPlan { params: PolicyParams(params) }
}

/// A deferred submission built from `params` that waits for nothing.
pub fn test_submission(params: Vec<u8>) -> DeferredSubmission {
	DeferredSubmission::independent(PolicyParams(params))
}

/// What a [`ScriptedPolicy`] answers for one batch.
pub type PrepareAnswer = Result<HashMap<DurableTxId, Preparation>, PolicyError>;

/// How a [`ScriptedPolicy`] answers each batch, given the batch's ids.
pub type PrepareScript =
	Box<dyn Fn(&[DurableTxId]) -> BoxFuture<'static, PrepareAnswer> + Send + Sync>;

/// What a [`ScriptedPolicy`] answers to every retry question.
#[derive(Clone, PartialEq, Eq)]
enum RetryAnswer {
	Retry,
	Final,
}

/// A policy that answers batches with a script and retries every failure
/// unless told otherwise, recording every question.
pub struct ScriptedPolicy {
	retry_answer: RetryAnswer,
	script: PrepareScript,
	retry_questions: Mutex<Vec<RetryQuestion>>,
	batches: Mutex<Vec<Vec<DeferredDurableTx>>>,
}

/// One [`SubmissionPolicy::can_retry`] call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetryQuestion {
	/// The entry asked about.
	pub entry: DurableTxEntry,
	/// The params its row stores.
	pub params: PolicyParams,
	/// Why it failed.
	pub failure: VerdictFailureKind,
}

impl ScriptedPolicy {
	/// A policy, answering every batch with `script`.
	pub fn from_script(script: PrepareScript) -> Self {
		Self {
			retry_answer: RetryAnswer::Retry,
			script,
			retry_questions: Mutex::new(Vec::new()),
			batches: Mutex::new(Vec::new()),
		}
	}

	/// A policy, answering every batch at once with what `answer`
	/// gives for its ids.
	pub fn answering_with(
		answer: impl Fn(&[DurableTxId]) -> PrepareAnswer + Send + Sync + 'static,
	) -> Self {
		Self::from_script(Box::new(move |ids| Box::pin(ready(answer(ids)))))
	}

	/// A policy, building every row it is asked about into new bytes:
	/// [`extrinsic_for_index`] of each build's index, from 0.
	pub fn building_everything() -> Self {
		let builds = AtomicU8::new(0);
		Self::answering_with(move |ids| {
			let answers = ids.iter().map(|id| {
				(*id, Preparation::Ready { extrinsic: next_build(&builds), params: None })
			});
			Ok(answers.collect())
		})
	}

	/// A policy that answers every row it is asked about with a wait for
	/// nothing in particular.
	pub fn always_waiting() -> Self {
		Self::answering_with(|ids| answer_all_with(ids, Preparation::Wait(WaitCondition::AskAgain)))
	}

	/// A policy, giving up on every row it is asked about.
	pub fn giving_up() -> Self {
		Self::giving_up_for(GiveUpReason::default())
	}

	/// A policy, giving up on every row it is asked about for `reason`.
	pub fn giving_up_for(reason: GiveUpReason) -> Self {
		Self::answering_with(move |ids| answer_all_with(ids, Preparation::GiveUp(reason.clone())))
	}

	/// A policy, whose builds never finish.
	pub fn never_answering() -> Self {
		Self::from_script(Box::new(|_| Box::pin(pending())))
	}

	/// This policy, answering that no failure is worth another attempt.
	pub fn declining_retries(self) -> Self {
		Self { retry_answer: RetryAnswer::Final, ..self }
	}

	/// Every retry question asked, in order.
	pub fn retry_questions(&self) -> Vec<RetryQuestion> {
		self.retry_questions.lock().clone()
	}

	/// The ids of every batch asked, in order.
	pub fn batches(&self) -> Vec<Vec<DurableTxId>> {
		self.batches.lock().iter().map(|batch| batch_ids(batch)).collect()
	}

	/// Every row handed over in any batch, in the order asked.
	pub fn rows_asked(&self) -> Vec<DeferredDurableTx> {
		self.batches.lock().iter().flatten().cloned().collect()
	}
}

#[async_trait::async_trait]
impl SubmissionPolicy for ScriptedPolicy {
	fn can_retry(
		&self,
		entry: &DurableTxEntry,
		params: &PolicyParams,
		failure: VerdictFailureKind,
	) -> bool {
		let question = RetryQuestion { entry: entry.clone(), params: params.clone(), failure };
		self.retry_questions.lock().push(question);
		self.retry_answer == RetryAnswer::Retry
	}

	async fn prepare(&self, batch: &[DeferredDurableTx]) -> PrepareAnswer {
		let ids: Vec<DurableTxId> = batch.iter().map(|deferred| deferred.id).collect();
		self.batches.lock().push(batch.to_vec());
		(self.script)(&ids).await
	}
}

/// The ids of the rows of `batch`, in order.
fn batch_ids(batch: &[DeferredDurableTx]) -> Vec<DurableTxId> {
	batch.iter().map(|row| row.id).collect()
}

/// The same `preparation` for every id of `ids`.
pub fn answer_all_with(ids: &[DurableTxId], preparation: Preparation) -> PrepareAnswer {
	Ok(ids.iter().map(|id| (*id, preparation.clone())).collect())
}

/// A script whose first build waits until the returned sender fires, and
/// every build answers with new bytes.
pub fn first_build_gated() -> (oneshot::Sender<()>, PrepareScript) {
	let (release, released) = oneshot::channel::<()>();
	let gate = Mutex::new(Some(released));
	let builds = AtomicU8::new(0);
	let script: PrepareScript = Box::new(move |ids| {
		let built = extrinsic_for_index(builds.fetch_add(1, Ordering::SeqCst));
		let answer = answer_all_with(ids, Preparation::Ready { extrinsic: built, params: None });
		let first_gate = gate.lock().take();
		Box::pin(async move {
			if let Some(released) = first_gate {
				let _ = released.await;
			}
			answer
		})
	});
	(release, script)
}

/// The bytes build `index` of [`ScriptedPolicy::building_everything`]
/// signs, counting from 0.
pub fn extrinsic_for_index(index: u8) -> MortalExtrinsic {
	extrinsic(100 + index, 100, 64)
}

/// What the first `count` builds of [`ScriptedPolicy::building_everything`]
/// broadcast, in order.
pub fn first_builds(count: u8) -> Vec<EncodedExtrinsic> {
	(0..count).map(|n| extrinsic_for_index(n).extrinsic).collect()
}

fn next_build(builds: &AtomicU8) -> MortalExtrinsic {
	extrinsic_for_index(builds.fetch_add(1, Ordering::SeqCst))
}

/// `extrinsics` as presigned submissions with no plan to rebuild them.
pub fn without_plan(extrinsics: Vec<MortalExtrinsic>) -> Vec<DurableSubmission> {
	extrinsics
		.into_iter()
		.map(|extrinsic| DurableSubmission { extrinsic, plan: None })
		.collect()
}

/// Records `extrinsic` as a pending row of `domain` rebuilt through `plan`,
/// without watching it.
pub fn insert_retryable(
	db: &Db,
	domain: &DomainId,
	extrinsic: MortalExtrinsic,
	plan: SubmissionPlan,
) -> DurableTxId {
	insert_with_plan(db, domain, extrinsic, Some(plan))
}
