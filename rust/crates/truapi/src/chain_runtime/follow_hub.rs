//! [`FollowHub`]: the one `chainHead_v1_follow` the core's own reads share on
//! a chain.
//!
//! A read runs as a closure handed a [`Lease`] on a pinned block, so every
//! read of one attempt sees the same state. The hub's task owns the follow and
//! every operation on it, and a handle only sends it requests, so a caller
//! that goes away leaves nothing running on the node.

use core::{future::Future, time::Duration};
use std::{
	collections::HashMap,
	sync::{
		Arc, Mutex, Weak,
		atomic::{AtomicU64, Ordering},
	},
};

use derive_more::Display;
use futures::{
	FutureExt, StreamExt,
	channel::{mpsc, oneshot},
	pin_mut,
	stream::BoxStream,
};
use sp_crypto_hashing::twox_128;
use subxt::{ArcMetadata, utils::H256};

use super::{
	ChainRuntime, ConnectionRegistry, ConnectionScope, EndedFollowRecord, FollowStarts,
	GenesisCheck, RuntimeCallCache, RuntimeChainProvider, RuntimeFailure, ScopeFollowIntents,
	ScopeTransactionOperations, scope_released,
};
use crate::{
	Spawner,
	chain::{HashAndNumber, Heads, NonceTracker, WatchedHead},
	time::Timer,
};

mod blocks;
mod task;

#[cfg(test)]
pub(crate) use blocks::Hold;
pub use blocks::{AtHeight, ScannedBlock};

/// Method tag for failures opening or using the hub.
const FOLLOW_HUB: &str = "follow_hub";

/// How long a run, or a wait for the first heads, may take.
const DEADLINE: Duration = Duration::from_secs(30);

/// The most keys one storage read takes, each of them an operation.
const STORAGE_KEYS: usize = 6;

/// The hubs of a runtime's core connections, by genesis hash.
pub(super) type FollowHubs = Mutex<HashMap<H256, FollowHub>>;

/// A handle on the one shared chainHead follow of a core chain connection,
/// cheap to clone.
#[derive(Clone)]
pub struct FollowHub {
	commands: mpsc::UnboundedSender<Command>,
	shared: Arc<Shared>,
}

/// What a hub's handles and its task both read.
struct Shared {
	/// Times the deadlines, the reopen pauses and the unpin wait.
	timer: Arc<dyn Timer>,
	/// The newest generation that has stopped, zero while none has.
	stopped: AtomicU64,
	/// Mints the id of each lease and read.
	next_id: AtomicU64,
}

impl Shared {
	fn next_id(&self) -> u64 {
		self.next_id.fetch_add(1, Ordering::Relaxed)
	}

	/// Whether the follow of `generation` has stopped. Generations only grow,
	/// and a new one starts after the last stopped.
	fn has_stopped(&self, generation: u64) -> bool {
		self.stopped.load(Ordering::SeqCst) >= generation
	}
}

/// The block a lease pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
	/// The newest best block the hub has reported.
	Best,
	/// The newest finalized block the hub has reported.
	Finalized,
	/// A block by hash, waited for within the deadline until the hub reports
	/// it. Unknown at once when the hub does not pin it and its number is at
	/// or below the hub's finalized block, which the follow will not report.
	Block(HashAndNumber),
}

/// Why a lease read failed.
#[derive(Clone, Debug, PartialEq, Eq, Display)]
pub enum HubError {
	/// The operation ran past its deadline.
	#[display("the read ran past its deadline")]
	Deadline,
	/// The follow stopped under the lease.
	#[display("the follow stopped under the read")]
	Stopped,
	/// The follow no longer holds the block, or never will.
	#[display("the follow does not hold the block")]
	UnknownBlock,
	/// The node could not reach the value.
	#[display("the node could not reach the value")]
	Inaccessible,
	/// The node or the host reported an error.
	#[display("{_0}")]
	Failed(String),
	/// The host refused the hub a connection to the chain, with its failure.
	#[display("{_0}")]
	Refused(RuntimeFailure),
	/// The follow could not be opened for now, with the reason.
	#[display("the chain could not be followed: {_0}")]
	Unavailable(String),
}

impl HubError {
	/// The failure of a read that needs the runtime of a block the follow
	/// reported none for.
	pub fn no_runtime() -> Self {
		Self::Failed("the follow reported no runtime for the block".to_string())
	}
}

/// Why [`FollowHub::run`] failed.
#[derive(Debug, PartialEq, Eq)]
pub enum RunError<E> {
	/// The hub could not lease a block or finish the operation in time.
	Hub(HubError),
	/// The operation returned its own error.
	Op(E),
}

/// What a handle asks of the hub's task.
enum Command {
	/// Lease the block `at` names once the follow holds it.
	Lease { id: u64, at: At, reply: oneshot::Sender<Result<Granted, HubError>> },
	/// The lease `id` was dropped, or its caller stopped waiting for it.
	Release { id: u64 },
	/// Run one operation on a leased block.
	Read(ReadRequest),
	/// The caller of the read `id` stopped waiting for it.
	Abandon { id: u64 },
	/// The metadata of the runtime at a leased block.
	Metadata { generation: u64, hash: H256, reply: oneshot::Sender<Result<ArcMetadata, HubError>> },
	/// Both heads, once the follow has reported them.
	Current { reply: oneshot::Sender<Result<Heads, HubError>> },
	/// What the record knows of the block at `number`.
	AtHeight { number: u64, reply: oneshot::Sender<AtHeight> },
	/// The number of the block `hash`, if the record holds it.
	NumberOf { hash: H256, reply: oneshot::Sender<Option<u64>> },
	/// A finalized block read outside the follow joins the finalized list.
	NoteFinalized(HashAndNumber),
	/// Feed `sink` the heads of `kind`.
	Heads { kind: WatchedHead, sink: mpsc::UnboundedSender<HashAndNumber> },
	/// Register the hold `id`, and answer once it is.
	Hold { id: u64, reply: oneshot::Sender<()> },
	/// Move the floor and the last block of the hold `id`.
	UpdateHold { id: u64, from: Option<u64>, until: Option<u64> },
	/// The hold `id` was dropped.
	ReleaseHold { id: u64 },
	/// What the hub scanned of the block `hash`, once any scan of it in
	/// flight has ended.
	Scanned { hash: H256, reply: oneshot::Sender<Option<Arc<ScannedBlock>>> },
	/// The metadata of the runtime with `spec_version`.
	MetadataFor { spec_version: u32, reply: oneshot::Sender<Result<ArcMetadata, HubError>> },
}

/// A lease the task granted.
struct Granted {
	generation: u64,
	block: HashAndNumber,
	/// The spec version of the block's runtime, when the follow reported a
	/// readable one.
	spec_version: Option<u32>,
}

/// One operation a lease asks the task to run.
struct ReadRequest {
	id: u64,
	generation: u64,
	hash: H256,
	kind: ReadKind,
	reply: oneshot::Sender<Result<ReadOutput, HubError>>,
}

/// The operation of a read.
#[derive(Clone)]
enum ReadKind {
	/// The values under these keys.
	Storage(Vec<Vec<u8>>),
	/// A runtime call.
	Call { function: String, arguments: Vec<u8> },
	/// The block's extrinsics.
	Body,
}

/// What a read answers.
enum ReadOutput {
	Storage(Vec<Option<Vec<u8>>>),
	Call(Vec<u8>),
	Body(Vec<Vec<u8>>),
}

impl ChainRuntime {
	/// The hub of the core connection to the chain with `genesis`, the only
	/// one live for that chain.
	///
	/// Core scope only: a hub lives as long as its runtime, which a product
	/// scope's connections do not.
	pub fn follow_hub(&self, genesis: H256) -> Result<FollowHub, RuntimeFailure> {
		std::debug_assert_matches!(
			self.scope,
			ConnectionScope::Core,
			"a hub outlives release_scope, so a product scope must not open one",
		);
		if !self.connections.lock().unwrap().contains_key(&self.scope) {
			return Err(scope_released(FOLLOW_HUB));
		}
		let mut hubs = self.hubs.lock().unwrap();
		Ok(hubs.entry(genesis).or_insert_with(|| FollowHub::start(self, genesis)).clone())
	}
}

impl FollowHub {
	/// A hub for `genesis`, its task spawned on `runtime` and idle until the
	/// first call that needs the follow.
	fn start(runtime: &ChainRuntime, genesis: H256) -> Self {
		let (commands, received) = mpsc::unbounded();
		let shared = Arc::new(Shared {
			timer: runtime.timer.clone(),
			stopped: AtomicU64::new(0),
			next_id: AtomicU64::new(1),
		});
		let task =
			task::Task::new(genesis, WeakChainRuntime::of(runtime), shared.clone(), received);
		runtime.spawner.spawn(task.run());
		Self { commands, shared }
	}

	/// Runs `op` on a lease within one deadline. If the follow stops under it,
	/// `op` runs once more on the new follow, for `Block` only if the new
	/// follow pins that block, so `op` must be safe to run twice.
	pub async fn run<T, E, F, Fut>(&self, at: At, op: F) -> Result<T, RunError<E>>
	where
		F: FnMut(Lease) -> Fut + Send,
		Fut: Future<Output = Result<T, E>> + Send,
	{
		let attempts = self.attempts(at, op).fuse();
		let deadline = self.shared.timer.sleep(DEADLINE).fuse();
		pin_mut!(attempts, deadline);
		futures::select_biased! {
			result = attempts => result,
			() = deadline => Err(RunError::Hub(HubError::Deadline)),
		}
	}

	/// The finalized and best heads of the follow that is open, once it has
	/// reported them. A follow that cannot be opened fails the wait at once.
	/// The hub is asked as this is called, ahead of anything asked of
	/// it before the answer is awaited.
	pub fn current(&self) -> impl Future<Output = Result<Heads, HubError>> + Send + 'static {
		let (reply, heads) = oneshot::channel();
		let sent = self.send(Command::Current { reply });
		let deadline = self.shared.timer.sleep(DEADLINE);
		async move {
			sent?;
			let (heads, deadline) = (heads.fuse(), deadline.fuse());
			pin_mut!(heads, deadline);
			futures::select_biased! {
				heads = heads => heads.unwrap_or(Err(HubError::Stopped)),
				() = deadline => Err(HubError::Deadline),
			}
		}
	}

	/// Heads of one kind, starting with the current one. The stream stays
	/// open across a stop the hub reopens from, and ends when an open fails.
	pub fn heads(&self, kind: WatchedHead) -> BoxStream<'static, HashAndNumber> {
		let (sink, heads) = mpsc::unbounded();
		// A task that has ended drops the sink, which ends the stream.
		let _ = self.send(Command::Heads { kind, sink });
		heads.boxed()
	}

	/// What the record knows of the block at `number` right now. It opens the
	/// follow and waits for nothing, so a hub with no heads yet holds no
	/// height.
	pub async fn at_height(&self, number: u64) -> Result<AtHeight, HubError> {
		let (reply, answer) = oneshot::channel();
		self.send(Command::AtHeight { number, reply })?;
		answer.await.map_err(|_| HubError::Stopped)
	}

	/// The number of the block `hash` if the follow pins it or the finalized
	/// list holds it right now. It takes no lease and waits for nothing: not
	/// for a follow, and not for the follow to report `hash`.
	pub async fn number_of(&self, hash: H256) -> Result<Option<u64>, HubError> {
		let (reply, answer) = oneshot::channel();
		self.send(Command::NumberOf { hash, reply })?;
		answer.await.map_err(|_| HubError::Stopped)
	}

	/// Adds a finalized block read outside the follow to the finalized list.
	pub fn note_finalized(&self, block: HashAndNumber) {
		let _ = self.send(Command::NoteFinalized(block));
	}

	/// Has the hub scan the finalized blocks it reports from now on, and its
	/// newest one, until the hold is dropped. It opens the follow, and
	/// returns once the hub has registered the hold, without waiting for the
	/// follow.
	///
	/// The hold starts open: it keeps blocks from the finalized block of the
	/// follow that is open, or from the first one the next follow reports
	/// when none is.
	pub async fn hold_finalized(&self) -> Result<HubHold, HubError> {
		let id = self.shared.next_id();
		let (reply, registered) = oneshot::channel();
		self.send(Command::Hold { id, reply })?;
		let hold = HubHold { hub: self.clone(), id };
		registered.await.map_err(|_| HubError::Stopped)?;
		Ok(hold)
	}

	/// What the hub scanned of the block `hash`, `None` when the scan record
	/// does not hold it. A scan of the block in flight is waited for.
	pub async fn scanned(&self, hash: H256) -> Result<Option<Arc<ScannedBlock>>, HubError> {
		let (reply, answer) = oneshot::channel();
		self.send(Command::Scanned { hash, reply })?;
		answer.await.map_err(|_| HubError::Stopped)
	}

	/// The metadata of the runtime with `spec_version`, from the connection's
	/// cache or downloaded at a block the follow pins that runs it, within
	/// the deadline.
	pub async fn metadata_for(&self, spec_version: u32) -> Result<ArcMetadata, HubError> {
		let (reply, metadata) = oneshot::channel();
		self.send(Command::MetadataFor { spec_version, reply })?;
		let (metadata, deadline) = (metadata.fuse(), self.shared.timer.sleep(DEADLINE).fuse());
		pin_mut!(metadata, deadline);
		futures::select_biased! {
			metadata = metadata => metadata.unwrap_or(Err(HubError::Stopped)),
			() = deadline => Err(HubError::Deadline),
		}
	}

	/// `op` on a lease, and once more if the follow stopped under a failed
	/// attempt.
	async fn attempts<T, E, F, Fut>(&self, at: At, mut op: F) -> Result<T, RunError<E>>
	where
		F: FnMut(Lease) -> Fut + Send,
		Fut: Future<Output = Result<T, E>> + Send,
	{
		let mut reran = false;
		loop {
			let lease = self.lease(at).await.map_err(RunError::Hub)?;
			let generation = lease.generation;
			match op(lease).await {
				Ok(output) => return Ok(output),
				Err(error) if !self.shared.has_stopped(generation) => {
					return Err(RunError::Op(error));
				},
				Err(_) if reran => return Err(RunError::Hub(HubError::Stopped)),
				Err(_) => reran = true,
			}
		}
	}

	/// A lease on the block `at` names, once the follow holds it.
	async fn lease(&self, at: At) -> Result<Lease, HubError> {
		let id = self.shared.next_id();
		let (reply, granted) = oneshot::channel();
		self.send(Command::Lease { id, at, reply })?;
		let release = ReleaseOnDrop { hub: self.clone(), id };
		let Granted { generation, block, spec_version } =
			granted.await.unwrap_or(Err(HubError::Stopped))?;
		Ok(Lease { block, spec_version, generation, release })
	}

	/// Sends `command` to the task, which is gone once its runtime is.
	fn send(&self, command: Command) -> Result<(), HubError> {
		self.commands.unbounded_send(command).map_err(|_| HubError::Stopped)
	}
}

/// A pinned block, released when the lease drops, its deadline passes or the
/// follow stops.
pub struct Lease {
	block: HashAndNumber,
	spec_version: Option<u32>,
	generation: u64,
	release: ReleaseOnDrop,
}

impl Lease {
	/// The pinned block.
	pub fn block(&self) -> HashAndNumber {
		self.block
	}

	/// The spec version of the runtime at the pinned block, which names its
	/// metadata. `None` when the follow reported no readable runtime there.
	pub fn spec_version(&self) -> Option<u32> {
		self.spec_version
	}

	/// The runtime metadata at the pinned block.
	pub async fn metadata(&self) -> Result<ArcMetadata, HubError> {
		let (reply, metadata) = oneshot::channel();
		self.release.hub.send(Command::Metadata {
			generation: self.generation,
			hash: self.block.hash,
			reply,
		})?;
		metadata.await.unwrap_or(Err(HubError::Stopped))
	}

	/// Values for `keys`, `None` where an entry is absent.
	pub async fn storage(&self, keys: Vec<Vec<u8>>) -> Result<Vec<Option<Vec<u8>>>, HubError> {
		if keys.is_empty() {
			return Ok(Vec::new());
		}
		if keys.len() > STORAGE_KEYS {
			return Err(HubError::Failed(format!(
				"a storage read takes at most {STORAGE_KEYS} keys, got {}",
				keys.len()
			)));
		}
		match self.read(ReadKind::Storage(keys)).await? {
			ReadOutput::Storage(values) => Ok(values),
			_ => Err(mismatched_answer()),
		}
	}

	/// The SCALE encoded result of a runtime call.
	pub async fn call(&self, function: &str, arguments: &[u8]) -> Result<Vec<u8>, HubError> {
		let call = ReadKind::Call { function: function.to_string(), arguments: arguments.to_vec() };
		match self.read(call).await? {
			ReadOutput::Call(output) => Ok(output),
			_ => Err(mismatched_answer()),
		}
	}

	/// The extrinsics in the pinned block.
	pub async fn body(&self) -> Result<Vec<Vec<u8>>, HubError> {
		match self.read(ReadKind::Body).await? {
			ReadOutput::Body(extrinsics) => Ok(extrinsics),
			_ => Err(mismatched_answer()),
		}
	}

	/// Asks the task for one operation and waits for its answer. Dropped
	/// before the answer, it tells the task to stop the operation.
	async fn read(&self, kind: ReadKind) -> Result<ReadOutput, HubError> {
		let hub = &self.release.hub;
		let id = hub.shared.next_id();
		let (reply, answer) = oneshot::channel();
		hub.send(Command::Read(ReadRequest {
			id,
			generation: self.generation,
			hash: self.block.hash,
			kind,
			reply,
		}))?;
		let mut abandon = AbandonOnDrop { hub, read: Some(id) };
		let answer = answer.await;
		abandon.read = None;
		answer.unwrap_or(Err(HubError::Stopped))
	}
}

/// A standing request that the hub scan finalized blocks, released when
/// dropped.
pub struct HubHold {
	hub: FollowHub,
	id: u64,
}

impl HubHold {
	/// Keeps scanned blocks from `from` up and stops scanning past `until`.
	///
	/// With no `until` the hold is open: it also keeps blocks from the hub's
	/// finalized block when it opened, lowered if a new follow starts below
	/// it, and is scanned for a bounded number of blocks past that one.
	pub fn update(&self, from: Option<u64>, until: Option<u64>) {
		let _ = self.hub.send(Command::UpdateHold { id: self.id, from, until });
	}
}

impl Drop for HubHold {
	fn drop(&mut self) {
		let _ = self.hub.send(Command::ReleaseHold { id: self.id });
	}
}

/// The storage key of `System.Events`.
pub fn system_events_key() -> Vec<u8> {
	[twox_128(b"System"), twox_128(b"Events")].concat()
}

fn mismatched_answer() -> HubError {
	HubError::Failed("the hub answered another kind of read".to_string())
}

/// Tells the task a lease is no longer held, or no longer waited for.
struct ReleaseOnDrop {
	hub: FollowHub,
	id: u64,
}

impl Drop for ReleaseOnDrop {
	fn drop(&mut self) {
		let _ = self.hub.send(Command::Release { id: self.id });
	}
}

/// Tells the task a read is no longer waited for, unless it was answered.
struct AbandonOnDrop<'a> {
	hub: &'a FollowHub,
	read: Option<u64>,
}

impl Drop for AbandonOnDrop<'_> {
	fn drop(&mut self) {
		if let Some(id) = self.read {
			let _ = self.hub.send(Command::Abandon { id });
		}
	}
}

/// A [`ChainRuntime`] whose shared maps are held weakly, so a hub's task
/// neither keeps its runtime alive nor outlives it.
#[derive(Clone)]
struct WeakChainRuntime {
	provider: Arc<dyn RuntimeChainProvider>,
	spawner: Spawner,
	timer: Arc<dyn Timer>,
	genesis_check: Option<Weak<dyn GenesisCheck>>,
	runtime_calls: RuntimeCallCache,
	next_transaction_operation_id: Arc<AtomicU64>,
	connections: Weak<ConnectionRegistry>,
	follow_starts: Weak<FollowStarts>,
	follow_intents: Weak<Mutex<HashMap<ConnectionScope, ScopeFollowIntents>>>,
	transaction_operations: Weak<Mutex<HashMap<ConnectionScope, ScopeTransactionOperations>>>,
	ended_follows: Weak<EndedFollowRecord>,
	hubs: Weak<FollowHubs>,
	nonces: Arc<Mutex<NonceTracker>>,
}

impl WeakChainRuntime {
	/// `runtime`'s core scope, without keeping its maps.
	fn of(runtime: &ChainRuntime) -> Self {
		Self {
			provider: runtime.provider.clone(),
			spawner: runtime.spawner.clone(),
			timer: runtime.timer.clone(),
			genesis_check: runtime.genesis_check.as_ref().map(Arc::downgrade),
			runtime_calls: runtime.runtime_calls.clone(),
			next_transaction_operation_id: runtime.next_transaction_operation_id.clone(),
			connections: Arc::downgrade(&runtime.connections),
			follow_starts: Arc::downgrade(&runtime.follow_starts),
			follow_intents: Arc::downgrade(&runtime.follow_intents),
			transaction_operations: Arc::downgrade(&runtime.transaction_operations),
			ended_follows: Arc::downgrade(&runtime.ended_follows),
			hubs: Arc::downgrade(&runtime.hubs),
			nonces: runtime.nonces.clone(),
		}
	}

	/// Whether every handle on the runtime has been dropped.
	fn is_gone(&self) -> bool {
		self.connections.strong_count() == 0
	}

	/// The runtime, while any handle on it lives.
	fn upgrade(&self) -> Option<ChainRuntime> {
		let genesis_check = match &self.genesis_check {
			Some(check) => Some(check.upgrade()?),
			None => None,
		};
		Some(ChainRuntime {
			provider: self.provider.clone(),
			spawner: self.spawner.clone(),
			scope: ConnectionScope::Core,
			connections: self.connections.upgrade()?,
			follow_starts: self.follow_starts.upgrade()?,
			follow_intents: self.follow_intents.upgrade()?,
			transaction_operations: self.transaction_operations.upgrade()?,
			next_transaction_operation_id: self.next_transaction_operation_id.clone(),
			timer: self.timer.clone(),
			genesis_check,
			runtime_calls: self.runtime_calls.clone(),
			ended_follows: self.ended_follows.upgrade()?,
			hubs: self.hubs.upgrade()?,
			nonces: self.nonces.clone(),
		})
	}
}

#[cfg(test)]
mod tests;
