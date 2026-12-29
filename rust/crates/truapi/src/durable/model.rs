//! What the ledger records about a durable transaction.

use subxt::utils::H256;

use super::policy::GiveUpReason;
use crate::chain::{HashAndNumber, Mortality};

/// The domain a transaction belongs to; selects the oracle that decides it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DomainId(String);

impl DomainId {
	/// A domain with this name.
	pub fn new(name: impl Into<String>) -> Self {
		Self(name.into())
	}

	/// The name stored in the ledger.
	pub fn as_str(&self) -> &str {
		&self.0
	}
}

/// A transaction's ledger id, in registration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DurableTxId(pub i64);

/// A transaction a deferred one waits for, and what its failure does to it.
pub struct TransactionDependency {
	/// A transaction already registered, on the dependent's chain.
	pub id: DurableTxId,
	/// What a failure for good of `id` does to the dependent.
	pub on_failure: OnDependencyFailure,
}

impl TransactionDependency {
	/// A dependency on `id` whose failure leaves the dependent to its
	/// policy, which is the default.
	pub fn new(id: DurableTxId) -> Self {
		Self { id, on_failure: OnDependencyFailure::Ignore }
	}
}

/// What a dependency's failure for good does to its dependent.
///
/// `Ignore` is always safe, so it is the default. It can be slow on an
/// unhealthy chain: when the dependency took effect in a block that was then
/// retracted, a dependent already submitted fails only once its own mortality
/// runs out. `Cascade` fails the dependent at once, but it is correct only
/// when the dependent cannot take effect without the dependency. Used
/// otherwise, it fails a dependent that was already submitted or seen
/// succeeding in a best block.
pub enum OnDependencyFailure {
	/// The dependent is released to its policy, which decides from the chain
	/// whether it can still be built.
	Ignore,
	/// The consumer is sure the dependent cannot take effect without it. The
	/// dependent fails as [`DurableTxFailureKind::Abandoned`] at the end of a
	/// recovery pass unless it is already final, even when it is submitted or
	/// took effect at a block that is not finalized, and so do the
	/// dependents that cascade from it.
	Cascade,
}

/// One dependency of a transaction its policy is asked to build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyStatusRecord {
	/// The dependency.
	pub id: DurableTxId,
	/// How it released its dependent.
	pub status: DependencyStatus,
}

/// How a dependency released its dependent. A dependency that has not taken
/// effect yet, or failed with [`OnDependencyFailure::Cascade`], never
/// reaches the policy: its dependent is not built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DependencyStatus {
	/// It took effect, at a best or a finalized block.
	Success,
	/// It failed for good, and its dependent ignores that.
	IgnoredFailure,
}

/// What a policy stores with each transaction it builds. Opaque to the
/// engine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PolicyParams(pub Vec<u8>);

/// How a transaction gets built: the params its domain's policy builds it
/// from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubmissionPlan {
	/// Handed back to the policy on every call.
	pub params: PolicyParams,
}

/// A caller-chosen operation that several transactions belong to: a label to
/// list and observe them by. It does not affect how they are built.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GroupId(String);

impl GroupId {
	/// A group with this name.
	pub fn new(name: impl Into<String>) -> Self {
		Self(name.into())
	}

	/// The name stored in the ledger.
	pub fn as_str(&self) -> &str {
		&self.0
	}
}

/// Where a transaction stands, with the evidence for it. Its `&'static str`
/// form is the `status` column value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::IntoStaticStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum DurableTxStatus {
	/// Waiting for its policy to build an attempt. Live, but nothing on chain
	/// can decide it.
	PendingSubmission,
	/// Submitted or about to be, with no evidence either way.
	Pending,
	/// Took effect at a block that is not finalized yet.
	PendingSuccess {
		/// The block it was seen at.
		at: HashAndNumber,
	},
	/// Took effect at a finalized block. Terminal.
	FinalizedSuccess {
		/// The block it was seen at, when the proof named one.
		at: Option<HashAndNumber>,
	},
	/// Can no longer take effect. Terminal.
	Failure(DurableTxFailureKind),
}

impl From<VerdictStatus> for DurableTxStatus {
	fn from(status: VerdictStatus) -> Self {
		match status {
			VerdictStatus::Pending => Self::Pending,
			VerdictStatus::PendingSuccess { at } => Self::PendingSuccess { at },
			VerdictStatus::FinalizedSuccess { at } => Self::FinalizedSuccess { at },
			VerdictStatus::Failure(kind) => Self::Failure(kind.into()),
		}
	}
}

impl DurableTxStatus {
	/// Whether a recovery pass or a submission watch may still decide it.
	pub fn awaits_verdict(self) -> bool {
		matches!(self, Self::Pending | Self::PendingSuccess { .. })
	}

	/// The block its success was seen at, if it has one.
	pub fn success_block(self) -> Option<HashAndNumber> {
		match self {
			Self::PendingSuccess { at } => Some(at),
			Self::FinalizedSuccess { at } => at,
			Self::PendingSubmission | Self::Pending | Self::Failure(_) => None,
		}
	}

	/// Whether nothing will ever change it again.
	pub fn is_final(self) -> bool {
		matches!(self, Self::FinalizedSuccess { .. } | Self::Failure(_))
	}
}

/// Why a transaction failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DurableTxFailureKind {
	/// No block included it, and no block can include it any more. Either its
	/// era ended, also when the node refused it for that, or its domain proved
	/// that no block after the finalized head can include it.
	Expired,
	/// It was included and its dispatch failed.
	DispatchFailed,
	/// The node refused it before it reached the pool, while its era was open.
	Rejected,
	/// It will never take effect: its policy gave up building it, or a
	/// dependency it cascades from failed.
	Abandoned,
}

impl From<VerdictFailureKind> for DurableTxFailureKind {
	fn from(kind: VerdictFailureKind) -> Self {
		match kind {
			VerdictFailureKind::Expired => Self::Expired,
			VerdictFailureKind::DispatchFailed => Self::DispatchFailed,
			VerdictFailureKind::Rejected => Self::Rejected,
		}
	}
}

/// What a verdict decides about a submitted attempt. It is never waiting
/// to be built or abandoned: a failure the policy retries becomes waiting
/// to be built when it is written, and only the submission executor
/// abandons a transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerdictStatus {
	/// No evidence either way yet.
	Pending,
	/// Took effect at a block that is not finalized yet.
	PendingSuccess {
		/// The block it was seen at.
		at: HashAndNumber,
	},
	/// Took effect at a finalized block.
	FinalizedSuccess {
		/// The block it was seen at, when the proof named one.
		at: Option<HashAndNumber>,
	},
	/// The attempt can no longer take effect.
	Failure(VerdictFailureKind),
}

/// Why a submitted attempt failed: what a policy is asked about when it
/// decides whether to build the transaction again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerdictFailureKind {
	/// No block included it, and no block can include it any more. Either its
	/// era ended, also when the node refused it for that, or its domain proved
	/// that no block after the finalized head can include it.
	Expired,
	/// It was included and its dispatch failed.
	DispatchFailed,
	/// The node refused it before it reached the pool, while its era was open.
	Rejected,
}

/// Which head a question is asked at.
#[derive(Clone, PartialEq, Eq)]
pub enum HeadKind {
	/// The finalized head.
	Finalized,
	/// The best head.
	Best,
}

/// The blocks that can include an attempt, as the ledger keeps them: from
/// the birth block up to, but not including, the death block. The birth
/// block's hash matters only to the signature, which is complete before the
/// engine sees the attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
	/// The birth block's number.
	pub birth: u64,
	/// How many blocks, from the birth block, can include the attempt.
	pub period: u64,
}

impl Window {
	/// The first block that can no longer include the attempt.
	pub fn death(&self) -> u64 {
		self.birth + self.period
	}
}

impl From<&Mortality> for Window {
	fn from(mortality: &Mortality) -> Self {
		Self { birth: mortality.birth().number, period: mortality.period() }
	}
}

/// One ledger row with a submitted attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DurableTxEntry {
	/// Ledger id.
	pub id: DurableTxId,
	/// The domain that registered it.
	pub domain: DomainId,
	/// The operation it belongs to, if any.
	pub group: Option<GroupId>,
	/// Hash of the extrinsic of the current attempt.
	pub tx_hash: H256,
	/// The window of the era it was signed with.
	pub window: Window,
	/// Where it stands.
	pub status: DurableTxStatus,
	/// Every block from birth through this one was searched and does not
	/// include the attempt. Only finalized blocks are searched, so no reorg
	/// can undo it.
	pub scanned_to: Option<u64>,
	/// How it is rebuilt, when a policy rebuilds it. A domain's oracle reads
	/// what the transaction does from its params.
	pub plan: Option<SubmissionPlan>,
}

/// A transaction waiting for its policy to build an attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeferredDurableTx {
	/// Ledger id.
	pub id: DurableTxId,
	/// The domain that registered it.
	pub domain: DomainId,
	/// The operation it belongs to, if any.
	pub group: Option<GroupId>,
	/// How it gets built.
	pub plan: SubmissionPlan,
	/// How many attempts its policy already built it into, which sets how
	/// long the next build waits.
	pub attempts: u32,
	/// Each transaction it depended on, all of which released it.
	pub dependencies: Vec<DependencyStatusRecord>,
}

/// A transaction as a group lists it: where it stands, its latest attempt,
/// and how it is built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DurableTxState {
	/// Ledger id.
	pub id: DurableTxId,
	/// Where it stands.
	pub status: DurableTxStatus,
	/// Hash of the extrinsic of its latest attempt, `None` before the first.
	pub tx_hash: Option<H256>,
	/// How many attempts its policy built, which is 0 for a presigned
	/// transaction.
	pub attempts: u32,
	/// How it is built, when a policy builds it.
	pub plan: Option<SubmissionPlan>,
	/// Why its policy gave it up. Empty unless it failed as
	/// [`DurableTxFailureKind::Abandoned`] because its policy gave up with a
	/// reason.
	pub give_up_reason: GiveUpReason,
}

/// A decision about one transaction, written only against the status and
/// attempt it was derived from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
	/// The status to write.
	pub status: VerdictStatus,
	/// How far the search has now read without finding the attempt. `None`
	/// keeps the recorded [`DurableTxEntry::scanned_to`].
	pub scanned_to: Option<u64>,
}

impl From<VerdictStatus> for Verdict {
	/// A verdict that leaves the recorded search cursor as it is.
	fn from(status: VerdictStatus) -> Self {
		Self { status, scanned_to: None }
	}
}
