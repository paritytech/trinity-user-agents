//! Fixtures shared by the durable engine's tests.

mod harness;
mod live;
mod policy;

pub use harness::{DeferredTxHarness, cascading_dependency, other_domain, test_domain};
pub use live::live_engine;
pub use policy::{
	PrepareAnswer, PrepareScript, RetryQuestion, ScriptedPolicy, answer_all_with,
	extrinsic_for_index, first_build_gated, first_builds, insert_retryable, test_plan,
	test_submission, without_plan,
};

use std::{
	collections::{BTreeSet, HashMap, HashSet, VecDeque},
	sync::Arc,
};

use futures::{
	channel::mpsc,
	stream::{BoxStream, StreamExt},
};
use parking_lot::{Mutex, MutexGuard};
use subxt::{
	tx::{TransactionValid, ValidationResult},
	utils::H256,
};
use tempfile::TempDir;

use super::{
	engine::{DurableDeps, DurableTxEngine},
	ladder::{PinnedView, SearchResult},
	model::{
		DomainId, DurableTxEntry, DurableTxId, DurableTxState, DurableTxStatus, HeadKind,
		SubmissionPlan, Window,
	},
	oracle::{CompletionOracle, DurableRegistry, PassScope, Unobservable},
};
use crate::{
	chain::{
		BlockBackend, ChainHeads, DispatchOutcome, EncodedExtrinsic, FinalizedHold, HashAndNumber,
		HeadEvent, Heads, HeldFinalized, MortalExtrinsic, Mortality, TxSubmitter, TxValidator,
		WatchEvent,
	},
	chain_runtime::{Hold, RuntimeFailure},
	store::{Db, open_temporary_core_db},
	time::ManualTimer,
};

/// Genesis hash of the chain every fixture lives on.
pub const GENESIS: H256 = H256([0xab; 32]);

/// A core database in a fresh temporary directory, so reads go through the
/// reader pool as they do in production.
pub fn open_db() -> (TempDir, Db) {
	open_temporary_core_db()
}

/// Block `number`, with a hash derived from it.
pub fn block(number: u64) -> HashAndNumber {
	HashAndNumber { hash: block_hash(number), number }
}

/// The hash [`block`] gives block `number`.
pub fn block_hash(number: u64) -> H256 {
	let mut hash = [0u8; 32];
	hash[..8].copy_from_slice(&number.to_be_bytes());
	H256(hash)
}

/// A distinct extrinsic, tagged `tag`, born at `birth` with `period`.
pub fn extrinsic(tag: u8, birth: u64, period: u64) -> MortalExtrinsic {
	MortalExtrinsic {
		extrinsic: EncodedExtrinsic::new(vec![4, tag]),
		mortality: Mortality::new(block(birth), period).unwrap(),
	}
}

/// How a group lists the presigned row of `extrinsic(tag, ..)` while it is
/// pending: with its hash and no plan.
pub fn pending_presigned(id: DurableTxId, tag: u8) -> DurableTxState {
	let tx_hash = Some(extrinsic(tag, 100, 64).extrinsic.hash());
	DurableTxState { id, status: DurableTxStatus::Pending, tx_hash, plan: None }
}

/// A pending entry of the `test` domain, born at `birth` with `period`.
pub fn entry(id: DurableTxId, birth: u64, period: u64) -> DurableTxEntry {
	DurableTxEntry {
		id,
		domain: DomainId::new("test"),
		group: None,
		tx_hash: H256::repeat_byte(u8::try_from(id.0).expect("test id fits in u8")),
		window: Window { birth, period },
		status: DurableTxStatus::Pending,
		scanned_to: None,
		plan: None,
	}
}

/// A domain that answers whatever the case says, for every transaction.
#[derive(Clone, Copy, Default)]
pub struct ScriptedScope {
	pub completed_at_finalized: bool,
	pub completed_at_best: bool,
	pub not_completed_at_finalized: bool,
	pub not_completed_at_best: bool,
}

impl PassScope for ScriptedScope {
	fn proven_completed(&self, _tx: &DurableTxEntry, head: HeadKind) -> bool {
		match head {
			HeadKind::Finalized => self.completed_at_finalized,
			HeadKind::Best => self.completed_at_best,
		}
	}

	fn proven_not_completed(&self, _tx: &DurableTxEntry, head: HeadKind) -> bool {
		match head {
			HeadKind::Finalized => self.not_completed_at_finalized,
			HeadKind::Best => self.not_completed_at_best,
		}
	}
}

/// A pinned view that answers every search with one result and counts them,
/// because two rules exist to avoid a search.
pub struct FakeView {
	heads: Heads,
	result: SearchResult,
	ranges: Mutex<Vec<(u64, u64)>>,
}

impl FakeView {
	/// Finalized at `finalized`, best ten blocks above it.
	pub fn new(finalized: u64, result: SearchResult) -> Self {
		Self {
			heads: Heads { finalized: block(finalized), best: block(finalized + 10) },
			result,
			ranges: Mutex::new(Vec::new()),
		}
	}

	/// How many searches ran.
	pub fn searches(&self) -> usize {
		self.ranges.lock().len()
	}

	/// The `(from, to)` of every search, in order.
	pub fn searched_ranges(&self) -> Vec<(u64, u64)> {
		self.ranges.lock().clone()
	}
}

#[async_trait::async_trait]
impl PinnedView for FakeView {
	fn heads(&self) -> Heads {
		self.heads
	}

	async fn search(&self, from: u64, to: u64, _tx_hash: H256) -> SearchResult {
		self.ranges.lock().push((from, to));
		self.result.clone()
	}
}

/// A linear chain answering all four chain capabilities from scripted state.
pub struct FakeChain {
	state: Mutex<ChainState>,
	holds: Arc<Mutex<FakeHolds>>,
}

/// The holds a [`FakeChain`] was asked for and the finalized blocks they
/// kept, as a backend that reads blocks only under a hold keeps them. Each
/// is the follow hub's own [`Hold`], so the fake keeps what the hub would.
#[derive(Default)]
pub struct FakeHolds {
	/// The holds not dropped yet, by the order they were registered in.
	live: HashMap<usize, Hold>,
	/// How many holds were ever registered.
	pub registered: usize,
	/// The finalized blocks read under a hold and still kept.
	kept: BTreeSet<u64>,
	/// The chain's finalized block when a hold was last registered or the
	/// chain last finalized through [`FakeChain::finalize_to`].
	finalized: u64,
}

impl FakeHolds {
	/// The holds not dropped yet, oldest first.
	pub(crate) fn live(&self) -> Vec<Hold> {
		let mut live: Vec<_> = self.live.iter().collect();
		live.sort_unstable_by_key(|(id, _)| **id);
		live.into_iter().map(|(_, hold)| *hold).collect()
	}

	/// Whether the finalized block at `number` was read under a hold that
	/// still keeps it.
	pub fn keeps(&self, number: u64) -> bool {
		self.kept.contains(&number)
	}

	/// Reads the finalized block at `number` if a hold wants it.
	fn read(&mut self, number: u64) {
		if self.live.values().any(|hold| hold.wants(number)) {
			self.kept.insert(number);
		}
	}

	/// Drops every kept block below the lowest floor of any hold.
	fn drop_unheld(&mut self) {
		match self.live.values().filter_map(Hold::floor).min() {
			Some(floor) => self.kept = self.kept.split_off(&floor),
			None => self.kept.clear(),
		}
	}
}

/// A hold registered on a [`FakeChain`].
struct HeldOnFakeChain {
	id: usize,
	holds: Arc<Mutex<FakeHolds>>,
}

impl HeldFinalized for HeldOnFakeChain {
	fn update(&self, from: Option<u64>, until: Option<u64>) {
		let mut holds = self.holds.lock();
		let finalized = holds.finalized;
		let Some(hold) = holds.live.get_mut(&self.id) else { return };
		hold.update(from, until, Some(finalized));
		holds.read(finalized);
		holds.drop_unheld();
	}
}

impl Drop for HeldOnFakeChain {
	fn drop(&mut self) {
		let mut holds = self.holds.lock();
		holds.live.remove(&self.id);
		holds.drop_unheld();
	}
}

/// What a [`FakeChain`] answers, and what it was asked.
pub struct ChainState {
	pub finalized: u64,
	pub best: u64,
	/// Heights whose canonical hash is not [`block_hash`], after a reorg.
	pub reorged: HashMap<u64, H256>,
	pub bodies: HashMap<H256, Vec<H256>>,
	pub outcomes: HashMap<(H256, H256), DispatchOutcome>,
	pub unreadable_heights: HashSet<u64>,
	pub unreadable_bodies: HashSet<H256>,
	pub unreadable_outcomes: HashSet<H256>,
	pub heads_unavailable: bool,
	pub validation: Result<ValidationResult, RuntimeFailure>,
	pub submit_fails: bool,
	pub submitted: Vec<EncodedExtrinsic>,
	pub watches: VecDeque<mpsc::UnboundedReceiver<WatchEvent>>,
	pub head_streams: VecDeque<mpsc::UnboundedReceiver<Result<HeadEvent, RuntimeFailure>>>,
	pub body_reads: usize,
	pub heads_reads: usize,
	/// Whether a finalized block answers only while a hold keeps it, as on a
	/// node that lets go of every block it is not asked to keep.
	pub serves_only_held: bool,
	/// Whether a hold cannot be registered.
	pub holds_unavailable: bool,
}

impl FakeChain {
	/// A chain finalized at `finalized` with its best block at `best`.
	pub fn new(finalized: u64, best: u64) -> Arc<Self> {
		Arc::new(Self {
			state: Mutex::new(ChainState {
				finalized,
				best,
				reorged: HashMap::new(),
				bodies: HashMap::new(),
				outcomes: HashMap::new(),
				unreadable_heights: HashSet::new(),
				unreadable_bodies: HashSet::new(),
				unreadable_outcomes: HashSet::new(),
				heads_unavailable: false,
				validation: Ok(ValidationResult::Valid(TransactionValid {
					priority: 0,
					requires: Vec::new(),
					provides: Vec::new(),
					longevity: 64,
					propagate: true,
				})),
				submit_fails: false,
				submitted: Vec::new(),
				watches: VecDeque::new(),
				head_streams: VecDeque::new(),
				body_reads: 0,
				heads_reads: 0,
				serves_only_held: false,
				holds_unavailable: false,
			}),
			holds: Arc::default(),
		})
	}

	/// The holds asked of the chain, and the blocks they keep.
	pub fn holds(&self) -> MutexGuard<'_, FakeHolds> {
		self.holds.lock()
	}

	/// Finalizes every block up to `number`, which is the best block too
	/// unless the chain is already past it. Each block a hold wants is read
	/// as it is finalized.
	pub fn finalize_to(&self, number: u64) {
		let mut state = self.state.lock();
		let mut holds = self.holds.lock();
		for finalized in state.finalized + 1..=number {
			holds.read(finalized);
		}
		state.finalized = state.finalized.max(number);
		state.best = state.best.max(number);
		holds.finalized = state.finalized;
	}

	/// Whether the block at `number` cannot be read: it is finalized, the
	/// chain serves only held blocks, and no hold keeps it.
	fn let_go(&self, state: &ChainState, number: u64) -> bool {
		state.serves_only_held && number <= state.finalized && !self.holds.lock().keeps(number)
	}

	/// The scripted state, to change or inspect.
	pub fn state(&self) -> MutexGuard<'_, ChainState> {
		self.state.lock()
	}

	/// Puts `tx_hash` in canonical block `number`, dispatched with `outcome`.
	pub fn include(&self, number: u64, tx_hash: H256, outcome: DispatchOutcome) {
		let mut state = self.state.lock();
		let hash = state.hash_at(number);
		state.bodies.entry(hash).or_default().push(tx_hash);
		state.outcomes.insert((hash, tx_hash), outcome);
	}

	/// The events the next submission reports, sent by the test.
	pub fn script_watch(&self) -> mpsc::UnboundedSender<WatchEvent> {
		let (sender, receiver) = mpsc::unbounded();
		self.state.lock().watches.push_back(receiver);
		sender
	}

	/// The events the next head subscription reports, sent by the test.
	pub fn script_heads(&self) -> mpsc::UnboundedSender<Result<HeadEvent, RuntimeFailure>> {
		let (sender, receiver) = mpsc::unbounded();
		self.state.lock().head_streams.push_back(receiver);
		sender
	}
}

impl ChainState {
	/// The canonical hash at `number`.
	pub fn hash_at(&self, number: u64) -> H256 {
		self.reorged.get(&number).copied().unwrap_or_else(|| block_hash(number))
	}

	fn number_of(&self, hash: H256) -> Option<u64> {
		let encoded = u64::from_be_bytes(hash.0[..8].try_into().unwrap());
		(encoded <= self.best && self.hash_at(encoded) == hash)
			.then_some(encoded)
			.or_else(|| {
				self.reorged
					.iter()
					.find(|(_, reorged)| **reorged == hash)
					.map(|(number, _)| *number)
			})
	}

	fn head(&self, number: u64) -> HashAndNumber {
		HashAndNumber { hash: self.hash_at(number), number }
	}
}

fn unavailable(method: &'static str) -> RuntimeFailure {
	RuntimeFailure::host_failure(method, "scripted failure")
}

#[async_trait::async_trait]
impl ChainHeads for FakeChain {
	async fn heads(&self, _genesis: H256) -> Result<Heads, RuntimeFailure> {
		let mut state = self.state.lock();
		state.heads_reads += 1;
		if state.heads_unavailable {
			return Err(unavailable("heads"));
		}
		Ok(Heads { finalized: state.head(state.finalized), best: state.head(state.best) })
	}

	async fn finalized_block(&self, _genesis: H256) -> Result<HashAndNumber, RuntimeFailure> {
		let state = self.state.lock();
		if state.heads_unavailable {
			return Err(unavailable("finalized_block"));
		}
		Ok(state.head(state.finalized))
	}

	async fn head_events(
		&self,
		_genesis: H256,
	) -> Result<BoxStream<'static, Result<HeadEvent, RuntimeFailure>>, RuntimeFailure> {
		self.state
			.lock()
			.head_streams
			.pop_front()
			.map(StreamExt::boxed)
			.ok_or_else(|| unavailable("head_events"))
	}
}

#[async_trait::async_trait]
impl BlockBackend for FakeChain {
	async fn block_hash(
		&self,
		_genesis: H256,
		number: u64,
	) -> Result<Option<H256>, RuntimeFailure> {
		let state = self.state.lock();
		if state.unreadable_heights.contains(&number) || self.let_go(&state, number) {
			return Err(unavailable("block_hash"));
		}
		Ok((number <= state.best).then(|| state.hash_at(number)))
	}

	async fn block_number(
		&self,
		_genesis: H256,
		hash: H256,
	) -> Result<Option<u64>, RuntimeFailure> {
		Ok(self.state.lock().number_of(hash))
	}

	async fn extrinsic_hashes(
		&self,
		_genesis: H256,
		at: HashAndNumber,
	) -> Result<Option<Vec<H256>>, RuntimeFailure> {
		let at = at.hash;
		let mut state = self.state.lock();
		state.body_reads += 1;
		let let_go = state.number_of(at).is_some_and(|number| self.let_go(&state, number));
		if state.unreadable_bodies.contains(&at) || let_go {
			return Err(unavailable("extrinsic_hashes"));
		}
		Ok(state.number_of(at).map(|_| state.bodies.get(&at).cloned().unwrap_or_default()))
	}

	async fn dispatch_outcome(
		&self,
		_genesis: H256,
		at: HashAndNumber,
		extrinsic_hash: H256,
	) -> Result<Option<DispatchOutcome>, RuntimeFailure> {
		let state = self.state.lock();
		if state.unreadable_outcomes.contains(&at.hash) || self.let_go(&state, at.number) {
			return Err(unavailable("dispatch_outcome"));
		}
		Ok(state.outcomes.get(&(at.hash, extrinsic_hash)).cloned())
	}

	async fn hold_finalized(&self, _genesis: H256) -> Result<FinalizedHold, RuntimeFailure> {
		let finalized = {
			let state = self.state.lock();
			if state.holds_unavailable {
				return Err(unavailable("hold_finalized"));
			}
			state.finalized
		};
		let mut holds = self.holds.lock();
		let id = holds.registered;
		holds.registered += 1;
		holds.finalized = finalized;
		holds.live.insert(id, Hold::open(Some(finalized)));
		holds.read(finalized);
		Ok(FinalizedHold::new(HeldOnFakeChain { id, holds: self.holds.clone() }))
	}
}

#[async_trait::async_trait]
impl TxValidator for FakeChain {
	async fn validate(
		&self,
		_genesis: H256,
		_extrinsic: &EncodedExtrinsic,
	) -> Result<ValidationResult, RuntimeFailure> {
		self.state.lock().validation.clone()
	}
}

#[async_trait::async_trait]
impl TxSubmitter for FakeChain {
	async fn submit_and_watch(
		&self,
		_genesis: H256,
		extrinsic: &EncodedExtrinsic,
	) -> Result<BoxStream<'static, WatchEvent>, RuntimeFailure> {
		let mut state = self.state.lock();
		if state.submit_fails {
			return Err(unavailable("submit_and_watch"));
		}
		state.submitted.push(extrinsic.clone());
		Ok(state
			.watches
			.pop_front()
			.map(StreamExt::boxed)
			.unwrap_or_else(|| futures::stream::pending().boxed()))
	}
}

/// Registers domains whose deferred transactions a test never builds.
pub trait ServesTestDomains {
	/// `self` with `domain` on the chain with genesis `chain`, decided by
	/// `oracle`, with a policy that never answers.
	fn serving_on(self, domain: DomainId, chain: H256, oracle: Arc<dyn CompletionOracle>) -> Self;

	/// [`Self::serving_on`] the fixtures' chain, [`GENESIS`].
	fn serving(self, domain: DomainId, oracle: Arc<dyn CompletionOracle>) -> Self;
}

impl ServesTestDomains for DurableRegistry {
	fn serving_on(self, domain: DomainId, chain: H256, oracle: Arc<dyn CompletionOracle>) -> Self {
		self.with_domain(domain, chain, oracle, Arc::new(ScriptedPolicy::never_answering()))
	}

	fn serving(self, domain: DomainId, oracle: Arc<dyn CompletionOracle>) -> Self {
		self.serving_on(domain, GENESIS, oracle)
	}
}

/// An engine over `chain` serving the `test` domain, decided by the search
/// alone, with time under the test's control.
pub fn test_engine(chain: &Arc<FakeChain>) -> (TempDir, Arc<DurableTxEngine>, Arc<ManualTimer>) {
	engine_with(
		chain,
		DurableRegistry::new().serving(DomainId::new("test"), Arc::new(Unobservable)),
	)
}

/// An engine over `chain` serving the domains of `registry`.
pub fn engine_with(
	chain: &Arc<FakeChain>,
	registry: DurableRegistry,
) -> (TempDir, Arc<DurableTxEngine>, Arc<ManualTimer>) {
	engine_with_spawner(chain, registry, crate::Spawner::for_test())
}

/// [`engine_with`], running its background tasks on `spawner`.
pub fn engine_with_spawner(
	chain: &Arc<FakeChain>,
	registry: DurableRegistry,
	spawner: crate::Spawner,
) -> (TempDir, Arc<DurableTxEngine>, Arc<ManualTimer>) {
	let (dir, db) = open_db();
	let timer = Arc::new(ManualTimer::default());
	let engine = DurableTxEngine::new(DurableDeps {
		db,
		registry,
		heads: chain.clone(),
		blocks: chain.clone(),
		validator: chain.clone(),
		submitter: chain.clone(),
		timer: timer.clone(),
		spawner,
	});
	(dir, engine, timer)
}

/// Records `extrinsic` as a pending row of `domain` without watching it, as a
/// previous process would have left it.
pub fn insert(db: &Db, domain: &DomainId, extrinsic: MortalExtrinsic) -> DurableTxId {
	insert_with_plan(db, domain, extrinsic, None)
}

/// [`insert`], for a row rebuilt through `plan` after a failure its policy
/// retries.
pub fn insert_with_plan(
	db: &Db,
	domain: &DomainId,
	extrinsic: MortalExtrinsic,
	plan: Option<SubmissionPlan>,
) -> DurableTxId {
	let domain = domain.clone();
	let write =
		db.write(move |tx| super::dao::insert(tx, &domain, None, &extrinsic, plan.as_ref()));
	futures::executor::block_on(write).unwrap()
}

/// An engine over `db` serving the domains of `registry`, on a chain that
/// never moves and with time that only the test moves.
pub fn engine_on(db: Db, registry: DurableRegistry) -> Arc<DurableTxEngine> {
	let chain = FakeChain::new(130, 140);
	DurableTxEngine::new(DurableDeps {
		db,
		registry,
		heads: chain.clone(),
		blocks: chain.clone(),
		validator: chain.clone(),
		submitter: chain,
		timer: Arc::new(ManualTimer::default()),
		spawner: crate::Spawner::for_test(),
	})
}
