//! The submission policy of the `coinage` domain. It says when a waiting transaction is
//! built, how long it waits and what ends it.
//!
//! * A transaction is built once all its inputs can be spent, however late that is. An unload also
//!   needs a free token, and the load of a top-up needs a payer who can sign and pay.
//! * It waits while an input is missing, locked or not known, and while the caller of an export has
//!   not committed it. `WaitLimit` says how long it waits for an input that is missing.
//! * It ends for one of the `EndReason`s. Most of the time its deadline has passed, and the best
//!   block shows that an input is missing.
//! * An attempt that failed is built again when [`is_retried`] says so.
//!
//! [`BuildRound`] decides and builds one batch of transactions.
//!
//! Only this policy retries. A transaction that it ends stays failed until the user, the
//! product or the next app start begins the work again.

mod build_round;
mod retries;

use core::time::Duration;
use std::{collections::HashMap, sync::Arc};

use self::{build_round::BuildRound, retries::is_retried};
use super::CoinageDeps;
use crate::{
	coinage::record_params::RecordParams,
	durable::{
		DeferredDurableTx, DurableTxEntry, DurableTxId, PolicyError, PolicyParams, Preparation,
		SubmissionPolicy, VerdictFailureKind, WaitCondition,
	},
};

/// Builds the layer's transactions.
pub struct CoinageSubmissionPolicy {
	deps: Arc<CoinageDeps>,
	token_read_limit: Duration,
}

impl CoinageSubmissionPolicy {
	/// A policy over `deps`, whose rounds wait `token_read_limit` for their unload tokens.
	pub fn new(deps: Arc<CoinageDeps>, token_read_limit: Duration) -> Self {
		Self { deps, token_read_limit }
	}
}

#[async_trait::async_trait]
impl SubmissionPolicy for CoinageSubmissionPolicy {
	fn can_retry(
		&self,
		_: &DurableTxEntry,
		params: &PolicyParams,
		failure: VerdictFailureKind,
	) -> bool {
		let now = (self.deps.clock)();
		RecordParams::from_params(params)
			.is_some_and(|params| is_retried(params.retry(), failure, now))
	}

	async fn prepare(
		&self,
		batch: &[DeferredDurableTx],
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError> {
		let Some(round) = BuildRound::open(&self.deps, self.token_read_limit).await? else {
			return Ok(batch.iter().map(|waiting| (waiting.id, ask_again())).collect());
		};
		let answers = round.prepare_batch(batch).await?;
		log_rebuilds(batch, &answers);
		Ok(answers)
	}
}

/// Warns about each transaction of `batch` that is built again. [`is_retried`] limits only
/// the time and not the number of tries, and each unload that fails on chain uses up a free
/// token.
fn log_rebuilds(batch: &[DeferredDurableTx], answers: &HashMap<DurableTxId, Preparation>) {
	for waiting in batch.iter().filter(|waiting| waiting.attempts > 0) {
		if matches!(answers.get(&waiting.id), Some(Preparation::Ready { .. })) {
			let (id, failed_attempts) = (waiting.id.0, waiting.attempts);
			tracing::warn!(id, failed_attempts, "a coinage transaction is built again");
		}
	}
}

/// The answer that leaves a transaction waiting, to be asked about again.
fn ask_again() -> Preparation {
	Preparation::Wait(WaitCondition::AskAgain)
}

fn policy_error(error: impl core::fmt::Display) -> PolicyError {
	PolicyError { reason: error.to_string() }
}
