//! [`SubmissionPolicy`]: how a domain builds the transactions it deferred,
//! and whether a failed attempt is built again.

use std::collections::HashMap;

use super::model::{
	DeferredDurableTx, DurableTxEntry, DurableTxId, PolicyParams, VerdictFailureKind,
};
use crate::chain::MortalExtrinsic;

/// Builds transactions that were registered before they could be signed, and
/// decides which proven failures are worth another attempt.
#[async_trait::async_trait]
pub trait SubmissionPolicy: Send + Sync {
	/// Whether `entry`, which failed for `failure`, goes back to
	/// [`Self::prepare`] instead of failing for good. Asked inside the write
	/// of its verdict, so it decides from what it is given, never waits and
	/// never touches the core database.
	fn can_retry(
		&self,
		entry: &DurableTxEntry,
		params: &PolicyParams,
		failure: VerdictFailureKind,
	) -> bool;

	/// What to do with each transaction of `batch`: the domain's waiting
	/// transactions the engine wants built now, of any group. A batch is never
	/// all of them, as it leaves out those still followed, cooling down or
	/// blocked by a dependency. Each one lists its dependencies, which all
	/// succeeded or failed with
	/// [`OnDependencyFailure::Ignore`](super::model::OnDependencyFailure::Ignore), so
	/// decide each transaction from itself, the ledger and the chain, never
	/// from what the batch holds. The answer has an entry for every
	/// transaction of `batch`. An error is never a verdict: the batch is asked
	/// again later.
	async fn prepare(
		&self,
		batch: &[DeferredDurableTx],
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError>;
}

/// A policy's answer for one deferred transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preparation {
	/// Signed and ready to submit.
	Ready {
		/// The attempt.
		extrinsic: MortalExtrinsic,
		/// Params that replace the row's from this attempt on, for what the
		/// policy learned while building it. `None` keeps the row's.
		params: Option<PolicyParams>,
	},
	/// It cannot be built yet. The engine asks again once `WaitCondition`
	/// holds, and after a fixed interval at the latest.
	Wait(WaitCondition),
	/// It can never be built. The transaction fails, and keeps the reason.
	GiveUp(GiveUpReason),
}

impl Preparation {
	/// Leaves the transaction waiting for nothing in particular, so that the engine asks about it
	/// again later.
	pub fn ask_again() -> Self {
		Self::Wait(WaitCondition::AskAgain)
	}
}

/// Why a policy gave a transaction up, in its domain's encoding.
///
/// The engine stores it with the failure and never reads it. Only the domain
/// gives it meaning. Empty when the policy names no reason.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GiveUpReason(pub Vec<u8>);

/// What a waiting transaction waits for, besides the fixed interval after
/// which the engine asks about it again anyway.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitCondition {
	/// Nothing the engine can watch. The transaction is asked about again
	/// after the fixed interval, or sooner when a transaction of its domain
	/// changes.
	AskAgain,
	/// The tag that [`DurableTxEngine::on_wait_tag`](super::DurableTxEngine::on_wait_tag)
	/// fires for the transaction's domain. The transaction is asked about
	/// again as soon as it fires.
	Tag(PendingSubmissionWaitTag),
}

/// A domain's name for something its waiting transactions can wait for, such
/// as one account's state. Only the domain gives it meaning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingSubmissionWaitTag(pub Vec<u8>);

/// Why a policy could not answer for a batch this time.
#[derive(Debug, Clone, thiserror::Error)]
#[error("submission policy could not prepare its batch: {reason}")]
pub struct PolicyError {
	/// What went wrong.
	pub reason: String,
}
