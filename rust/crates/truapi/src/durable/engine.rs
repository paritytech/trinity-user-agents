//! [`DurableTxEngine`]: registration, status reads and the work that settles
//! every registered transaction.

mod executor;
mod pass;
mod recovery;
mod registration;
mod reporting;
mod tracker;
mod verdict;

use std::sync::Arc;

use futures::{future::AbortHandle, stream::BoxStream};
use parking_lot::Mutex;
use subxt::utils::H256;

use super::{
	block_keeper::BlockKeeper,
	dao,
	model::{DomainId, DurableTxId, DurableTxState, DurableTxStatus, GroupId},
	oracle::DurableRegistry,
	ownership::Ownership,
};
use crate::{
	BackgroundTask, Spawner,
	chain::{BlockBackend, ChainHeads, TxSubmitter, TxValidator},
	store::{Db, DbError},
	time::Timer,
	wake::WakeSignal,
};
use executor::SubmissionExecutor;

pub use recovery::RecoveryError;
pub use registration::{
	DeferredSubmission, DurableRequest, DurableSubmission, EmptyRequest, RegistrationError,
};
pub use reporting::DurableWorkObserver;

/// What the engine runs on.
pub struct DurableDeps {
	/// The core database holding the ledger.
	pub db: Db,
	/// The oracle of every domain the engine serves.
	pub registry: DurableRegistry,
	/// Finalized and best heads.
	pub heads: Arc<dyn ChainHeads>,
	/// Block hashes, bodies and dispatch outcomes.
	pub blocks: Arc<dyn BlockBackend>,
	/// Pre-submission validation.
	pub validator: Arc<dyn TxValidator>,
	/// Submission and watching.
	pub submitter: Arc<dyn TxSubmitter>,
	/// Every wait the engine makes.
	pub timer: Arc<dyn Timer>,
	/// Runs registrations, submission watches and work reporting.
	pub spawner: Spawner,
}

/// Follows registered transactions to a verdict.
///
/// Registration writes ledger rows and hands each extrinsic to a submission
/// watch once they are committed. Whatever no watch owns, including everything
/// a previous process left live, is decided by recovery passes from the chain.
/// Rows left for a policy to build are built by the submission executor. The
/// engine never signs or deletes anything itself.
pub struct DurableTxEngine {
	db: Db,
	registry: Arc<DurableRegistry>,
	heads: Arc<dyn ChainHeads>,
	blocks: Arc<dyn BlockBackend>,
	validator: Arc<dyn TxValidator>,
	submitter: Arc<dyn TxSubmitter>,
	timer: Arc<dyn Timer>,
	spawner: Spawner,
	ownership: Arc<Ownership>,
	/// Wakes running recovery loops.
	recovery_wakes: WakeSignal,
	/// Asks the host for recovery when no loop is running to hear a wake.
	host_wakes: WakeSignal,
	pass_lock: futures::lock::Mutex<()>,
	reporter: Mutex<Option<AbortHandle>>,
	/// Held for its builder, which stops when the engine is dropped.
	_executor: SubmissionExecutor,
	/// Holds the finalized blocks builds and recovery passes read.
	keeper: Arc<BlockKeeper>,
	/// Runs the keeper until the engine is dropped.
	_keeping: BackgroundTask,
}

impl DurableTxEngine {
	/// An engine over `deps`.
	pub fn new(deps: DurableDeps) -> Arc<Self> {
		let (executor, builder) = SubmissionExecutor::new();
		let registry = Arc::new(deps.registry);
		let (keeper, guard_drops) =
			BlockKeeper::new(deps.db.clone(), registry.clone(), deps.blocks.clone());
		let keeping = deps.spawner.create_task(keeper.clone().run(guard_drops));
		let engine = Arc::new(Self {
			db: deps.db,
			registry,
			heads: deps.heads,
			blocks: deps.blocks,
			validator: deps.validator,
			submitter: deps.submitter,
			timer: deps.timer,
			spawner: deps.spawner,
			ownership: Arc::default(),
			recovery_wakes: WakeSignal::default(),
			host_wakes: WakeSignal::default(),
			pass_lock: futures::lock::Mutex::new(()),
			reporter: Mutex::new(None),
			_executor: executor,
			keeper,
			_keeping: keeping,
		});
		engine.start_builder(builder);
		engine
	}

	/// The status of `id`, or `None` when no such transaction exists.
	pub async fn status(&self, id: DurableTxId) -> Result<Option<DurableTxStatus>, DbError> {
		self.db.read(move |conn| dao::status(conn, id)).await
	}

	/// [`Self::status`], again after every commit that changes it.
	pub fn observe_status(
		&self,
		id: DurableTxId,
	) -> BoxStream<'static, Result<Option<DurableTxStatus>, DbError>> {
		dao::observe_status(&self.db, id)
	}

	/// The transactions of `group`, in registration order.
	pub async fn group(
		&self,
		domain: &DomainId,
		group: &GroupId,
	) -> Result<Vec<DurableTxState>, DbError> {
		let (domain, group) = (domain.clone(), group.clone());
		self.db.read(move |conn| dao::group(conn, &domain, &group)).await
	}

	/// [`Self::group`], again after every commit that changes it.
	pub fn observe_group(
		&self,
		domain: &DomainId,
		group: &GroupId,
	) -> BoxStream<'static, Result<Vec<DurableTxState>, DbError>> {
		dao::observe_group(&self.db, domain.clone(), group.clone())
	}

	/// Genesis hash of the chain `domain` lives on.
	fn chain_of(&self, domain: &DomainId) -> Option<H256> {
		self.registry.chain(domain)
	}
}

#[cfg(test)]
mod tests;
