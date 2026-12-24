//! [`ScarcityTransferPolicy`]: builds each NFT transfer when the engine submits it,
//! from chain state read fresh at the best head.

use std::{collections::HashMap, sync::Arc};

use subxt::utils::H256;

use super::{
	chain::{KeyLocks, ScarcityChain, ScarcityNft, TransferContext},
	move_budget::{MoveBudget, MoveBudgetSource},
	transfer::NftTransfer,
	transfer_params::{
		InstanceRevision, SourceRevision, TransferMode, TransferParams, TransferSigner,
	},
};
use crate::{
	chain::{ExtrinsicService, MortalExtrinsic},
	durable::{
		DeferredDurableTx, DependencyStatus, DependencyStatusRecord, DurableTxEntry, DurableTxId,
		PolicyError, PolicyParams, Preparation, SubmissionPolicy, VerdictFailureKind,
		WaitCondition,
	},
	host_internal::extrinsic::Sr25519Signer,
	nft::{ImportedSecretStore, ItemKey, ItemSigner, TransferFailure, holding_change_tag},
	unix_time::current_unix_secs,
};

/// Attempts after which a transfer is given up, so a rejection that repeats
/// cannot loop forever.
const MAX_ATTEMPTS: u32 = 5;

/// How long a registered transfer may keep waiting for its NFT or for a lock to
/// end before it is given up, so its item never stays in use for good.
pub const TRANSFER_WAIT_LIMIT_SECS: u64 = 30 * 60;

/// What the policy runs on.
pub struct ScarcityTransferPolicyDeps {
	/// Scarcity storage, read fresh for every batch.
	pub chain: Arc<dyn ScarcityChain>,
	/// Signs with the derived keys transfers spend.
	pub signer: Arc<dyn ItemSigner>,
	/// Holds the secrets of the imported keys transfers spend.
	pub imported: ImportedSecretStore,
	/// Builds each transfer.
	pub extrinsics: Arc<ExtrinsicService>,
	/// Genesis of the chain that runs the pallet.
	pub genesis: H256,
	/// The fee-less move budget, read once per batch.
	pub budget: Arc<dyn MoveBudgetSource>,
}

/// Builds NFT transfers: one `Scarcity::transfer` or `Scarcity::transfer_by_holder`
/// per spent key, as its mode says.
pub struct ScarcityTransferPolicy {
	deps: ScarcityTransferPolicyDeps,
}

impl ScarcityTransferPolicy {
	/// A policy over `deps`.
	pub fn new(deps: ScarcityTransferPolicyDeps) -> Self {
		Self { deps }
	}
}

/// One deferred transfer with everything needed to judge and build it.
struct PlannedTransfer {
	id: DurableTxId,
	attempts: u32,
	params: TransferParams,
	dependencies: Vec<DependencyStatusRecord>,
}

impl PlannedTransfer {
	/// Whether a transaction it waited for, its PGAS claim, failed for good.
	fn has_failed_dependency(&self) -> bool {
		self.dependencies
			.iter()
			.any(|record| record.status == DependencyStatus::IgnoredFailure)
	}
}

/// What the chain says about one planned transfer at the best head.
#[derive(Clone)]
struct TransferView {
	/// What the source key holds.
	source: Option<ScarcityNft>,
	/// What the destination key holds.
	destination: Option<ScarcityNft>,
	/// Whether a failed transfer locked the source key.
	locked: bool,
	/// Where the instance of the transfer's `source_revision` stands now, at
	/// whichever key holds it.
	expected_now: Option<ScarcityNft>,
}

/// What every transfer of one batch is built with.
struct BatchBuild {
	/// Builds every transfer of the batch born at the same finalized head.
	extrinsics: ExtrinsicService,
	/// Unix time of the host's clock, which wait limits are measured in.
	now: u64,
	/// The fee-less move budget the runtime declares now.
	budget: MoveBudget,
}

impl BatchBuild {
	/// The build of transfers born at the finalized head of `context`, through
	/// `extrinsics` with the runtime there cached.
	async fn born_at(
		extrinsics: &ExtrinsicService,
		genesis: H256,
		context: TransferContext,
		budget: MoveBudget,
	) -> Result<Self, PolicyError> {
		let extrinsics = extrinsics
			.cache_runtime_at(genesis, context.birth)
			.await
			.map_err(policy_error)?;
		Ok(Self { extrinsics, now: current_unix_secs(), budget })
	}
}

/// What the chain says to do with one transfer this time.
#[derive(Clone)]
enum TransferDecision {
	/// It can never land, for this cause.
	GiveUp(TransferFailure),
	/// Its NFT is not at the source, or the source is locked. It waits for
	/// the condition, and then the engine asks the policy again.
	Wait(WaitCondition),
	/// Build this transfer of the instance the source holds, at its revision now.
	Build(NftTransfer),
}

/// What signing a planned transfer came to.
enum SignedTransfer {
	/// Ready to submit.
	Ready(Preparation),
	/// The signer is unavailable for now, as when signed out or when a store
	/// read failed. The transfer waits.
	Unavailable,
	/// The transfer can never be signed, because no imported secret is stored
	/// for its source. It is given up.
	Unsignable,
}

#[async_trait::async_trait]
impl SubmissionPolicy for ScarcityTransferPolicy {
	/// Every proven failure is built again, except a paid attempt that failed
	/// at dispatch, which already cost a fee. The next build reads the chain
	/// afresh and gives up once the transfer can never land.
	fn can_retry(
		&self,
		_: &DurableTxEntry,
		params: &PolicyParams,
		kind: VerdictFailureKind,
	) -> bool {
		let paid =
			TransferParams::try_from(params).is_ok_and(|params| params.mode == TransferMode::Paid);
		!(paid && kind == VerdictFailureKind::DispatchFailed)
	}

	async fn prepare(
		&self,
		batch: &[DeferredDurableTx],
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError> {
		let (planned, undecodable) = planned_transfers(batch);
		let context = self.deps.chain.transfer_context().await.map_err(policy_error)?;
		let views = self.read_transfer_views(context.best.hash, &planned).await?;
		let budget = self.deps.budget.current_budget().await.map_err(policy_error)?;
		let build =
			BatchBuild::born_at(&self.deps.extrinsics, self.deps.genesis, context, budget).await?;
		let mut prepared: HashMap<DurableTxId, Preparation> = undecodable
			.into_iter()
			.map(|id| (id, give_up(TransferFailure::Other)))
			.collect();
		for (transfer, view) in planned.iter().zip(views) {
			let answer = self.preparation_of(transfer, view, &build).await;
			prepared.insert(transfer.id, answer);
		}
		Ok(prepared)
	}
}

impl ScarcityTransferPolicy {
	/// What the chain holds at `at` for each of `planned`, in order.
	async fn read_transfer_views(
		&self,
		at: H256,
		planned: &[PlannedTransfer],
	) -> Result<Vec<TransferView>, PolicyError> {
		let sources: Vec<ItemKey> = planned.iter().map(|planned| planned.params.source).collect();
		let destinations: Vec<ItemKey> =
			planned.iter().map(|planned| planned.params.destination).collect();
		let expected: Vec<u64> = planned
			.iter()
			.filter_map(|planned| planned.params.source_revision.recorded())
			.map(|revision| revision.instance)
			.collect();
		let chain = &self.deps.chain;
		let (sources_held, destinations_held, locks, expected_held) = futures::future::try_join4(
			chain.nfts_at(at, &sources),
			chain.nfts_at(at, &destinations),
			chain.locks_at(at, &sources),
			chain.instances_at(at, &expected),
		)
		.await
		.map_err(policy_error)?;
		let expected_now = align_expected_instances(planned, expected_held);
		let reads = ChainReads {
			sources: sources_held,
			destinations: destinations_held,
			locks,
			expected_now,
		};
		Ok(zip_views(reads))
	}

	/// The answer for `transfer`. A transfer that cannot be signed yet, as
	/// without a session, waits like any other, so its wait limit still
	/// applies.
	async fn preparation_of(
		&self,
		transfer: &PlannedTransfer,
		view: TransferView,
		build: &BatchBuild,
	) -> Preparation {
		let nft_transfer = match decide_from_chain(transfer, view, &build.budget) {
			TransferDecision::GiveUp(failure) => return give_up(failure),
			TransferDecision::Wait(condition) => {
				return wait_within_limit(transfer, build.now, condition);
			},
			TransferDecision::Build(nft_transfer) => nft_transfer,
		};
		match self.sign_transfer(transfer, &nft_transfer, build).await {
			SignedTransfer::Ready(ready) => ready,
			SignedTransfer::Unsignable => give_up(TransferFailure::Other),
			SignedTransfer::Unavailable => {
				wait_within_limit(transfer, build.now, WaitCondition::AskAgain)
			},
		}
	}

	/// What signing `nft_transfer` for `transfer` came to: ready, with the
	/// instance and revision it was built at recorded in its params, or why not.
	async fn sign_transfer(
		&self,
		transfer: &PlannedTransfer,
		nft_transfer: &NftTransfer,
		build: &BatchBuild,
	) -> SignedTransfer {
		let signer = match self.signer_for(&transfer.params).await {
			Ok(Some(signer)) => signer,
			Ok(None) => return SignedTransfer::Unsignable,
			Err(error) => return log_unsigned_transfer(error),
		};
		let genesis = self.deps.genesis;
		let signed = match transfer.params.mode {
			TransferMode::FeeLess => {
				build.extrinsics.sign_nft_transfer(genesis, &signer, nft_transfer).await
			},
			TransferMode::Paid => {
				build.extrinsics.sign_paid_nft_transfer(genesis, &signer, nft_transfer).await
			},
		};
		signed
			.map(|extrinsic| ready_preparation(transfer, nft_transfer, extrinsic))
			.map_or_else(log_unsigned_transfer, SignedTransfer::Ready)
	}

	/// The signer of the source key of `params`, or `None` when it is an
	/// imported key whose secret is not stored. Fails without a session or
	/// when the store cannot be read.
	async fn signer_for(
		&self,
		params: &TransferParams,
	) -> Result<Option<Sr25519Signer>, PolicyError> {
		match params.signer {
			TransferSigner::Derived(slot) => {
				self.deps.signer.item_signer(slot).map(Some).map_err(policy_error)
			},
			TransferSigner::Imported => self.imported_signer(&params.source).await,
		}
	}

	/// The signer of the imported key `source`, or `None` when its secret is
	/// not stored.
	async fn imported_signer(
		&self,
		source: &ItemKey,
	) -> Result<Option<Sr25519Signer>, PolicyError> {
		let secret = self.deps.imported.secret_of(source).await.map_err(policy_error)?;
		secret
			.map(|secret| Sr25519Signer::from_secret_bytes(secret.as_bytes()))
			.transpose()
			.map_err(policy_error)
	}
}

/// `transfer` ready to submit as `extrinsic`, with the instance and revision
/// `nft_transfer` was built at recorded in its params.
fn ready_preparation(
	transfer: &PlannedTransfer,
	nft_transfer: &NftTransfer,
	extrinsic: MortalExtrinsic,
) -> Preparation {
	let NftTransfer { instance, state_nonce, .. } = *nft_transfer;
	let source_revision = SourceRevision::Built(InstanceRevision { instance, state_nonce });
	let params = TransferParams { source_revision, ..transfer.params };
	Preparation::Ready { extrinsic, params: Some(params.into()) }
}

/// [`SignedTransfer::Unavailable`], after logging the `error` that kept the
/// transfer from being signed.
fn log_unsigned_transfer(error: impl core::fmt::Display) -> SignedTransfer {
	tracing::warn!(%error, "NFT transfer not signed");
	SignedTransfer::Unavailable
}

/// The transfers of `batch` whose params decode, and the ids of the rows
/// whose params do not. Only registration writes these params, so a row
/// that does not decode can never be built.
fn planned_transfers(batch: &[DeferredDurableTx]) -> (Vec<PlannedTransfer>, Vec<DurableTxId>) {
	use itertools::Itertools;
	batch.iter().map(planned_transfer).partition_result()
}

/// `deferred` as a transfer, or its id when its params do not decode.
fn planned_transfer(deferred: &DeferredDurableTx) -> Result<PlannedTransfer, DurableTxId> {
	TransferParams::try_from(&deferred.plan.params)
		.map(|params| PlannedTransfer {
			id: deferred.id,
			attempts: deferred.attempts,
			params,
			dependencies: deferred.dependencies.clone(),
		})
		.map_err(|_| deferred.id)
}

/// What the chain answers for one batch, one entry per transfer in order.
struct ChainReads {
	sources: Vec<Option<ScarcityNft>>,
	destinations: Vec<Option<ScarcityNft>>,
	locks: KeyLocks,
	expected_now: Vec<Option<ScarcityNft>>,
}

/// One view per transfer from `reads`.
fn zip_views(reads: ChainReads) -> Vec<TransferView> {
	let ChainReads { sources, destinations, locks: KeyLocks { now, until }, expected_now } = reads;
	let locked = until.into_iter().map(move |until| until.is_some_and(|until| until > now));
	let views = sources.into_iter().zip(destinations).zip(locked).zip(expected_now);
	views
		.map(|(((source, destination), locked), expected_now)| TransferView {
			source,
			destination,
			locked,
			expected_now,
		})
		.collect()
}

/// Where the instance of each of `planned` stands now, in order, from
/// `found`, which answers only for the transfers with a source revision.
fn align_expected_instances(
	planned: &[PlannedTransfer],
	found: Vec<Option<ScarcityNft>>,
) -> Vec<Option<ScarcityNft>> {
	let mut found = found.into_iter();
	let mut next_found = || found.next().flatten();
	planned
		.iter()
		.map(|transfer| transfer.params.source_revision.recorded().and_then(|_| next_found()))
		.collect()
}

/// [`Preparation::GiveUp`] once `transfer` waited past its limit, at unix
/// time `now`, and a wait for `condition` before that.
fn wait_within_limit(
	transfer: &PlannedTransfer,
	now: u64,
	condition: WaitCondition,
) -> Preparation {
	if now >= transfer.params.give_up_after {
		return give_up(TransferFailure::TimedOut);
	}
	Preparation::Wait(condition)
}

/// The answer that gives a transfer up for `failure`.
fn give_up(failure: TransferFailure) -> Preparation {
	Preparation::GiveUp(failure.into())
}

/// What the chain says about `transfer`, against the move `budget`. A source
/// that does not hold the instance waits for what it holds to change, unless
/// the instance has moved on, and a transfer with nothing recorded yet waits
/// for its source to hold any. An occupied destination, a paid move whose
/// PGAS claim failed and a fee-less move of an exhausted NFT fail at once. A
/// lock holds back only a fee-less move: a paid one clears it.
fn decide_from_chain(
	transfer: &PlannedTransfer,
	view: TransferView,
	budget: &MoveBudget,
) -> TransferDecision {
	if let Some(failure) = never_landing_failure(transfer, &view) {
		return TransferDecision::GiveUp(failure);
	}
	let Some(held) = view.source.filter(|held| is_expected_instance(transfer, held)) else {
		return decide_without_instance(transfer, &view);
	};
	let fee_less = transfer.params.mode == TransferMode::FeeLess;
	if fee_less && budget.is_exhausted(held.moves) {
		return TransferDecision::GiveUp(TransferFailure::MovesExhausted);
	}
	if fee_less && view.locked {
		return TransferDecision::Wait(WaitCondition::AskAgain);
	}
	let ScarcityNft { instance, state_nonce, .. } = held;
	let destination = transfer.params.destination;
	TransferDecision::Build(NftTransfer { instance, state_nonce, destination })
}

/// Why `transfer` can never land, whatever its source holds, or `None` when
/// it still can. It is paid and its claim failed, it used its attempts, or its
/// destination is taken.
fn never_landing_failure(
	transfer: &PlannedTransfer,
	view: &TransferView,
) -> Option<TransferFailure> {
	if transfer.params.mode == TransferMode::Paid && transfer.has_failed_dependency() {
		return Some(TransferFailure::Unfunded);
	}
	let used_up = transfer.attempts >= MAX_ATTEMPTS || view.destination.is_some();
	used_up.then_some(TransferFailure::Other)
}

/// Whether `held` is the instance `transfer` moves: the one its last
/// attempt was built at, or any before its first attempt. The first build
/// moves whatever the source holds. A revision recorded at handoff only lets
/// the transfer give up once that instance moves on without it.
fn is_expected_instance(transfer: &PlannedTransfer, held: &ScarcityNft) -> bool {
	let attempted = transfer.params.source_revision.built();
	attempted.is_none_or(|revision| held.instance == revision.instance)
}

/// What to do with `transfer` while its source does not hold the instance it
/// moves. It gives up once the instance has moved past the revision the
/// source held it at. None of this transfer's attempts can have moved it,
/// since each one has a final verdict before the engine builds the transfer
/// again, so someone else took it. Otherwise it waits for what the source
/// holds to change. A reorg can undo the move this sees at the best head, and
/// then the transfer has given up early. Starting the operation again moves it.
fn decide_without_instance(transfer: &PlannedTransfer, view: &TransferView) -> TransferDecision {
	if has_moved_on(transfer, view) {
		return TransferDecision::GiveUp(TransferFailure::MovedByOtherParty);
	}
	let tag = holding_change_tag(&transfer.params.source);
	TransferDecision::Wait(WaitCondition::Tag(tag))
}

/// Whether the instance `transfer` moves now stands past the revision its
/// source held it at.
fn has_moved_on(transfer: &PlannedTransfer, view: &TransferView) -> bool {
	let revision = transfer.params.source_revision.recorded();
	revision.is_some_and(|revision| revision.is_passed_by(view.expected_now))
}

fn policy_error(error: impl core::fmt::Display) -> PolicyError {
	PolicyError { reason: error.to_string() }
}

#[cfg(test)]
mod tests;
