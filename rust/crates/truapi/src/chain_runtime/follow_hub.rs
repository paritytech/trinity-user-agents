//! The follow hub: the one `chainHead_v1_follow` a core chain connection keeps
//! for the core's own reads.
//!
//! A read borrows a pinned block through a [`Lease`] inside
//! [`FollowHub::run`], or takes heads from the follow's block events. One task
//! per hub owns the follow. It tracks the blocks the node reports, routes
//! operation events to the reads that started them, unpins blocks no lease
//! holds, and opens a new follow after a stop.

use core::{future::Future, mem, pin::pin, time::Duration};
use std::{
	collections::{BTreeMap, HashMap, VecDeque},
	sync::{Arc, Weak},
};

use derive_more::Display;
use futures::{
	StreamExt,
	channel::{mpsc, oneshot},
	future::{Either, select},
	stream::BoxStream,
};
use parity_scale_codec::{Compact, Decode, Encode};
use parking_lot::Mutex;
use subxt::{
	ArcMetadata, Metadata,
	config::{Config, substrate::SubstrateHeader},
	ext::frame_metadata::RuntimeMetadataPrefixed,
	utils::H256,
};
use tracing::{debug, warn};
use truapi::v01::{
	OperationStartedResult, RemoteChainHeadBodyRequest, RemoteChainHeadCallRequest,
	RemoteChainHeadFollowItem as Event, RemoteChainHeadFollowRequest,
	RemoteChainHeadHeaderRequest, RemoteChainHeadStopOperationRequest,
	RemoteChainHeadStorageRequest, RemoteChainHeadUnpinRequest, RuntimeType, StorageQueryItem,
	StorageQueryType,
};

use super::{ChainRuntime, ConnectionScope, RuntimeFailure, RuntimeFailureKind};
use crate::{
	chain::{HashAndNumber, Heads, WatchedHead},
	time::{Backoff, Timer},
};

/// How long one operation has, queue time and every attempt included. It is
/// also how long a block stays pinned after it was finalized past or pruned,
/// and how long the hub waits on a node reply of its own.
const DEADLINE: Duration = Duration::from_secs(30);
/// Storage keys, calls and bodies in flight on the follow at once, below the
/// 16 operations the spec guarantees.
const OPERATION_LIMIT: usize = 12;
/// How long a read waits for the follow's first block, above smoldot's cold start.
const FIRST_BLOCK_WAIT: Duration = Duration::from_secs(120);
/// Finalized hashes kept for [`FollowHub::finalized_hash`], and unpinned
/// hashes kept so a lease on one fails instead of waiting.
const REMEMBERED_BLOCKS: usize = 512;
const METADATA: &str = "follow_hub_metadata";
const FIRST_REOPEN_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_REOPEN_PAUSE: Duration = Duration::from_secs(30);

/// A handle on the one shared chainHead follow of a core chain connection,
/// cheap to clone.
#[derive(Clone)]
pub struct FollowHub {
	shared: Arc<Shared>,
	runtime: ChainRuntime,
}

/// The block a lease pins.
#[derive(Clone, Copy, Debug)]
pub enum At {
	/// The newest best block the hub has reported.
	Best,
	/// A block by hash, waited for within the deadline until the hub reports it.
	Hash(H256),
}

impl At {
	/// The hash to lease, once the follow has reported the head the lease needs.
	fn known(self, state: &State) -> Option<H256> {
		match self {
			Self::Best => state.best.map(|best| best.hash),
			Self::Hash(hash) => state.finalized.map(|_| hash),
		}
	}
}

/// Why a lease read failed.
#[derive(Clone, Debug, Display, PartialEq, Eq)]
pub enum HubError {
	/// The operation ran past its deadline.
	#[display("the read ran past its deadline")]
	Deadline,
	/// The follow stopped under the lease.
	#[display("the chain follow stopped")]
	Stopped,
	/// The hub has unpinned the block.
	#[display("the block is no longer pinned")]
	UnknownBlock,
	/// The node could not reach the value.
	#[display("the node could not reach the value")]
	Inaccessible,
	/// The node reported an error.
	#[display("{_0}")]
	Failed(String),
}

impl HubError {
	/// The failure a caller of `method` sees for this error.
	pub fn into_failure(self, method: &'static str) -> RuntimeFailure {
		match self {
			Self::Deadline | Self::Stopped => {
				RuntimeFailure::unavailable_with_reason(method, self.to_string())
			},
			other => RuntimeFailure::host_failure(method, other.to_string()),
		}
	}
}

/// Why [`FollowHub::run`] failed.
#[derive(Debug)]
pub enum RunError<E> {
	/// The hub could not lease a block or finish the operation in time.
	Hub(HubError),
	/// The operation returned its own error.
	Op(E),
}

impl RunError<HubError> {
	/// The failure a caller of `method` sees for this error.
	pub fn into_failure(self, method: &'static str) -> RuntimeFailure {
		let (Self::Hub(error) | Self::Op(error)) = self;
		error.into_failure(method)
	}
}

impl ChainRuntime {
	/// The hub of the core connection to the chain with `genesis`, the only
	/// one live for that chain.
	pub async fn follow_hub(&self, genesis: H256) -> Result<FollowHub, RuntimeFailure> {
		let shared = self
			.follow_hubs
			.lock()
			.entry(genesis)
			.or_insert_with(|| Shared::new(genesis, self.timer.clone()))
			.clone();
		let runtime = Self { scope: ConnectionScope::Core, ..self.clone() };
		Ok(FollowHub { shared, runtime })
	}
}

/// What every handle on one hub shares with the hub's task.
pub(super) struct Shared {
	genesis: H256,
	timer: Arc<dyn Timer>,
	state: Mutex<State>,
	commands: mpsc::UnboundedSender<Command>,
}

/// What a read or a dropped lease asks of the hub's task, with the follow it
/// was made on.
enum Command {
	Release(u64, H256),
	StopOperation(u64, String, usize),
	Reopen(u64),
}

#[derive(Default)]
struct State {
	/// Follows that stopped or failed to open, which names the current one.
	generation: u64,
	/// The current follow's finalized head, once it has sent `initialized`.
	finalized: Option<HashAndNumber>,
	/// The current follow's best head, once it has sent `bestBlockChanged`.
	best: Option<HashAndNumber>,
	/// Blocks the current follow reported and still pins.
	blocks: HashMap<H256, Block>,
	/// Finalized blocks any follow reported, pinned or not.
	finalized_hashes: BTreeMap<u64, H256>,
	/// Blocks the hub unpinned, oldest first.
	unpinned: VecDeque<H256>,
	operations: HashMap<String, Operation>,
	/// Operation slots in use.
	used: usize,
	subscribers: Vec<(WatchedHead, mpsc::UnboundedSender<HashAndNumber>)>,
	/// Woken on every change a waiter may be waiting for.
	waiters: Vec<oneshot::Sender<()>>,
	/// The task's command queue, until the first read starts the task.
	unstarted: Option<mpsc::UnboundedReceiver<Command>>,
}

struct Block {
	number: u64,
	/// The spec version of the block's runtime, when the follow reported one
	/// it could read.
	spec_version: Option<u32>,
	leases: usize,
	/// When the block was finalized past or pruned.
	done_at: Option<Duration>,
}

/// Key and value pairs: storage entries, or under an empty key the output of
/// a call or the extrinsics of a body.
type Items = Vec<(Vec<u8>, Vec<u8>)>;

/// One operation's results so far. Its events can arrive before the read
/// that started it has learned its id.
#[derive(Default)]
struct Operation {
	items: Items,
	end: Option<Result<(), HubError>>,
	reader: Option<oneshot::Sender<Result<Items, HubError>>>,
}

impl State {
	fn changed(&mut self) {
		for waiter in self.waiters.drain(..) {
			let _ = waiter.send(());
		}
	}

	/// `head` once the follow has reported it, or an error once a follow
	/// stopped or failed to open since `seen` was first filled.
	fn live<T>(&self, seen: &mut Option<u64>, head: Option<T>) -> Option<Result<T, HubError>> {
		let stopped = *seen.get_or_insert(self.generation) != self.generation;
		head.map(Ok).or(stopped.then_some(Err(HubError::Stopped)))
	}

	fn set_head(&mut self, kind: WatchedHead, block: HashAndNumber) {
		match kind {
			WatchedHead::Best => self.best = Some(block),
			WatchedHead::Finalized => self.finalized = Some(block),
		}
		self.subscribers
			.retain(|(wanted, sender)| *wanted != kind || sender.unbounded_send(block).is_ok());
	}

	/// Ends the follow `generation`, failing its leases and operations.
	fn stop(&mut self, generation: u64) {
		if self.generation != generation {
			return;
		}
		self.generation += 1;
		// A new follow can report again only the blocks above the finalized one.
		let finalized = self.finalized.take().map_or(0, |finalized| finalized.number);
		self.best = None;
		let passed = self.blocks.drain().filter(|(_, block)| block.number <= finalized);
		self.unpinned.extend(passed.map(|(hash, _)| hash));
		let surplus = self.unpinned.len().saturating_sub(REMEMBERED_BLOCKS);
		self.unpinned.drain(..surplus);
		self.operations.clear();
		self.used = 0;
		self.changed();
	}

	/// Gives back `weight` operation slots taken on the follow `generation`.
	fn free(&mut self, generation: u64, weight: usize) {
		if self.generation == generation {
			self.used -= weight;
			self.changed();
		}
	}

	fn block(&self, hash: &[u8]) -> Result<HashAndNumber, String> {
		let hash = H256::from_slice(hash);
		let block = self.blocks.get(&hash).ok_or("the node named a block it never reported")?;
		Ok(HashAndNumber { hash, number: block.number })
	}

	/// Records the end of an operation and hands it to its read, if known.
	fn end(&mut self, operation_id: String, items: Items, end: Result<(), HubError>) {
		let operation = self.operations.entry(operation_id.clone()).or_default();
		operation.items.extend(items);
		operation.end = Some(end);
		self.settle(&operation_id);
	}

	fn settle(&mut self, operation_id: &str) {
		let ready = |operation: &Operation| operation.end.is_some() && operation.reader.is_some();
		if self.operations.get(operation_id).is_some_and(ready) &&
			let Some(Operation { items, end: Some(end), reader: Some(reader) }) =
				self.operations.remove(operation_id)
		{
			let _ = reader.send(end.map(|()| items));
		}
	}

	/// Forgets and returns the blocks to unpin: no lease holds them and they
	/// were finalized past or pruned a deadline ago.
	fn sweep(&mut self, now: Duration) -> Vec<H256> {
		let due = |block: &Block| {
			block.leases == 0 && block.done_at.is_some_and(|done_at| now >= done_at + DEADLINE)
		};
		let unpinned: Vec<H256> =
			self.blocks.extract_if(|_, block| due(block)).map(|(hash, _)| hash).collect();
		self.unpinned.extend(&unpinned);
		let surplus = self.unpinned.len().saturating_sub(REMEMBERED_BLOCKS);
		self.unpinned.drain(..surplus);
		unpinned
	}
}

impl Shared {
	fn new(genesis: H256, timer: Arc<dyn Timer>) -> Arc<Self> {
		let (commands, unstarted) = mpsc::unbounded();
		let state = State { unstarted: Some(unstarted), ..State::default() };
		Arc::new(Self { genesis, timer, state: Mutex::new(state), commands })
	}

	/// Waits until `check` answers, asking again after every change.
	async fn wait<T>(&self, mut check: impl FnMut(&mut State) -> Option<T>) -> T {
		loop {
			let changed = {
				let mut state = self.state.lock();
				if let Some(answer) = check(&mut state) {
					return answer;
				}
				let (waiter, changed) = oneshot::channel();
				state.waiters.push(waiter);
				changed
			};
			let _ = changed.await;
		}
	}

	/// `future`'s output, or `None` once `limit` passed first.
	async fn bounded<T>(&self, limit: Duration, future: impl Future<Output = T>) -> Option<T> {
		match select(pin!(future), self.timer.sleep(limit)).await {
			Either::Left((output, _)) => Some(output),
			Either::Right(_) => None,
		}
	}
}

impl FollowHub {
	/// Runs `op` on a lease within one deadline, which starts once the follow
	/// has reported a finalized block and, for `Best`, a best one. If the
	/// follow stops under it, `op` runs once more on the new follow, for
	/// `Hash` only if the new follow reports that block, so `op` must be safe
	/// to run twice.
	pub async fn run<T, E, F, Fut>(&self, at: At, mut op: F) -> Result<T, RunError<E>>
	where
		F: FnMut(Lease) -> Fut + Send,
		Fut: Future<Output = Result<T, E>> + Send,
	{
		self.first(|state| at.known(state)).await.map_err(RunError::Hub)?;
		let attempts = async {
			let mut rerun = false;
			loop {
				let lease = match self.lease(at).await {
					Ok(lease) => lease,
					Err(HubError::Stopped) if !rerun => {
						rerun = true;
						continue;
					},
					Err(error) => return Err(RunError::Hub(error)),
				};
				let generation = lease.generation;
				let result = op(lease).await;
				let stopped = self.shared.state.lock().generation != generation;
				if result.is_ok() || rerun || !stopped {
					return result.map_err(RunError::Op);
				}
				rerun = true;
			}
		};
		let ended = self.shared.bounded(DEADLINE, attempts).await;
		ended.unwrap_or(Err(RunError::Hub(HubError::Deadline)))
	}

	/// The newest finalized and best heads, once the follow has reported
	/// them. Fails when the follow cannot open or reports no block in time.
	pub async fn current(&self) -> Result<Heads, HubError> {
		self.first(|state| Some(Heads { finalized: state.finalized?, best: state.best? })).await
	}

	/// The newest finalized head, without waiting for the follow to name a
	/// best block. Fails like [`Self::current`].
	pub async fn finalized(&self) -> Result<HashAndNumber, HubError> {
		self.first(|state| state.finalized).await
	}

	/// What `head` reads from the follow, waited for until its first block is due.
	async fn first<T>(&self, head: impl Fn(&State) -> Option<T>) -> Result<T, HubError> {
		self.open();
		let mut seen = None;
		let live = self.shared.wait(|state| state.live(&mut seen, head(state)));
		self.shared.bounded(FIRST_BLOCK_WAIT, live).await.unwrap_or(Err(HubError::Deadline))
	}

	/// Heads of one kind, starting with the current one and kept open across
	/// stops.
	pub fn heads(&self, kind: WatchedHead) -> BoxStream<'static, HashAndNumber> {
		self.open();
		let (sender, heads) = mpsc::unbounded();
		let mut state = self.shared.state.lock();
		let current = match kind {
			WatchedHead::Best => state.best,
			WatchedHead::Finalized => state.finalized,
		};
		if let Some(block) = current {
			let _ = sender.unbounded_send(block);
		}
		state.subscribers.push((kind, sender));
		heads.boxed()
	}

	/// The hash of a finalized block the follow has reported, for checking
	/// that a block is canonical. The hub may have unpinned it.
	pub fn finalized_hash(&self, number: u64) -> Option<H256> {
		self.shared.state.lock().finalized_hashes.get(&number).copied()
	}

	/// The number of a block the follow reported and still pins.
	pub fn block_number(&self, hash: H256) -> Option<u64> {
		self.shared.state.lock().blocks.get(&hash).map(|block| block.number)
	}

	#[cfg(test)]
	pub(crate) fn operations(&self) -> usize {
		self.shared.state.lock().operations.len()
	}

	/// Starts the hub's task the first time a read asks for the follow.
	fn open(&self) {
		let Some(commands) = self.shared.state.lock().unstarted.take() else { return };
		// The task's runtime does not hold the hubs, so a hub nobody can reach
		// any more drops, which ends its task and its follow.
		let runtime = ChainRuntime { follow_hubs: Arc::default(), ..self.runtime.clone() };
		self.runtime
			.spawner
			.spawn(drive(Arc::downgrade(&self.shared), runtime, commands));
	}

	async fn lease(&self, at: At) -> Result<Lease, HubError> {
		let mut seen = None;
		let pinned = |state: &mut State| {
			let hash = match state.live(&mut seen, at.known(state))? {
				Ok(hash) => hash,
				Err(error) => return Some(Err(error)),
			};
			match state.blocks.get_mut(&hash) {
				Some(block) => {
					block.leases += 1;
					let (number, spec_version) = (block.number, block.spec_version);
					Some(Ok((HashAndNumber { hash, number }, spec_version, state.generation)))
				},
				// Not reported yet, as far as the hub can tell.
				None if matches!(at, At::Hash(_)) && !state.unpinned.contains(&hash) => None,
				None => Some(Err(HubError::UnknownBlock)),
			}
		};
		let (block, spec_version, generation) = self.shared.wait(pinned).await?;
		Ok(Lease { hub: self.clone(), block, spec_version, generation })
	}

	/// Takes `weight` operation slots on the follow `generation`, waiting for them.
	async fn slots(&self, generation: u64, weight: usize) -> Result<Running, HubError> {
		let mut waited = false;
		let take = |state: &mut State| {
			if state.generation != generation {
				return Some(Err(HubError::Stopped));
			}
			if state.used + weight > OPERATION_LIMIT {
				if !mem::replace(&mut waited, true) {
					debug!("a follow hub operation waits for a slot");
				}
				return None;
			}
			state.used += weight;
			Some(Ok(()))
		};
		self.shared.wait(take).await?;
		Ok(Running { shared: self.shared.clone(), generation, weight, operation_id: None })
	}
}

/// An operation's slots, and its id while it runs: dropped then, the task stops it first.
struct Running {
	shared: Arc<Shared>,
	generation: u64,
	weight: usize,
	operation_id: Option<String>,
}

impl Drop for Running {
	fn drop(&mut self) {
		match self.operation_id.take() {
			Some(operation_id) => {
				let stop = Command::StopOperation(self.generation, operation_id, self.weight);
				let _ = self.shared.commands.unbounded_send(stop);
			},
			None => self.shared.state.lock().free(self.generation, self.weight),
		}
	}
}

/// A pinned block, released when the lease drops, its deadline passes or the
/// follow stops.
pub struct Lease {
	hub: FollowHub,
	block: HashAndNumber,
	spec_version: Option<u32>,
	generation: u64,
}

impl Drop for Lease {
	fn drop(&mut self) {
		self.tell(Command::Release(self.generation, self.block.hash));
	}
}

impl Lease {
	/// The pinned block.
	pub fn block(&self) -> HashAndNumber {
		self.block
	}

	/// The runtime metadata at the pinned block, at the highest stable
	/// version the runtime lists. The connection keeps it for every block of
	/// the same spec version.
	pub async fn metadata(&self) -> Result<ArcMetadata, HubError> {
		let unusable = |what: &str| HubError::Failed(format!("{what} runtime metadata"));
		let spec_version = self.spec_version.ok_or_else(|| unusable("the follow reported no"))?;
		let connection = self.hub.runtime.connection_for(METADATA, &self.genesis()).await;
		let config = connection.and_then(|connection| connection.chain_config(METADATA));
		let config = config.map_err(|failure| self.failed(&failure))?;
		if let Some(metadata) = config.metadata_for_spec_version(spec_version) {
			return Ok(metadata);
		}
		let versions = match self.call("Metadata_metadata_versions", &[]).await {
			Ok(versions) => Vec::<u32>::decode(&mut &versions[..]).unwrap_or_default(),
			Err(HubError::Failed(_)) => Vec::new(),
			Err(error) => return Err(error),
		};
		let stable = versions.into_iter().filter(|version| *version != u32::MAX).max();
		let metadata = match stable {
			Some(version) => {
				let output = self.call("Metadata_metadata_at_version", &version.encode()).await?;
				Option::<(Compact<u32>, RuntimeMetadataPrefixed)>::decode(&mut &output[..])
			},
			None => {
				let output = self.call("Metadata_metadata", &[]).await?;
				<(Compact<u32>, RuntimeMetadataPrefixed)>::decode(&mut &output[..]).map(Some)
			},
		};
		let (_, metadata) = metadata.ok().flatten().ok_or_else(|| unusable("undecodable"))?;
		let metadata = Metadata::try_from(metadata).map_err(|_| unusable("unsupported"))?;
		let metadata = Arc::new(metadata);
		config.set_metadata_for_spec_version(spec_version, metadata.clone());
		Ok(metadata)
	}

	/// Values for `keys`, in operations within the limit, `None` where an
	/// entry is absent.
	pub async fn storage(&self, keys: Vec<Vec<u8>>) -> Result<Vec<Option<Vec<u8>>>, HubError> {
		let mut found = HashMap::new();
		for keys in keys.chunks(OPERATION_LIMIT) {
			let query =
				|key: &Vec<u8>| StorageQueryItem { key: key.clone(), query_type: StorageQueryType::Value };
			let request = RemoteChainHeadStorageRequest {
				genesis_hash: self.genesis(),
				follow_subscription_id: follow_id(self.generation),
				hash: self.block.hash.as_bytes().to_vec(),
				items: keys.iter().map(query).collect(),
				child_trie: None,
			};
			let runtime = self.hub.runtime.clone();
			let started = async move { Ok(runtime.remote_chain_head_storage(request).await?.operation) };
			found.extend(self.operate(keys.len(), started).await?);
		}
		Ok(keys.iter().map(|key| found.get(key).cloned()).collect())
	}

	/// The SCALE encoded result of a runtime call.
	pub async fn call(&self, function: &str, args: &[u8]) -> Result<Vec<u8>, HubError> {
		let request = RemoteChainHeadCallRequest {
			genesis_hash: self.genesis(),
			follow_subscription_id: follow_id(self.generation),
			hash: self.block.hash.as_bytes().to_vec(),
			function: function.to_string(),
			call_parameters: args.to_vec(),
		};
		let runtime = self.hub.runtime.clone();
		let started = async move { Ok(runtime.remote_chain_head_call(request).await?.operation) };
		let output = self.operate(1, started).await?;
		Ok(output.into_iter().next().map_or_default(|(_, output)| output))
	}

	/// The extrinsics in the pinned block.
	pub async fn body(&self) -> Result<Vec<Vec<u8>>, HubError> {
		let request = RemoteChainHeadBodyRequest {
			genesis_hash: self.genesis(),
			follow_subscription_id: follow_id(self.generation),
			hash: self.block.hash.as_bytes().to_vec(),
		};
		let runtime = self.hub.runtime.clone();
		let started = async move { Ok(runtime.remote_chain_head_body(request).await?.operation) };
		let body = self.operate(1, started).await?;
		Ok(body.into_iter().map(|(_, extrinsic)| extrinsic).collect())
	}

	fn genesis(&self) -> Vec<u8> {
		self.hub.shared.genesis.as_bytes().to_vec()
	}

	fn tell(&self, command: Command) {
		let _ = self.hub.shared.commands.unbounded_send(command);
	}

	/// Runs the operation `start` starts, which takes `weight` slots.
	async fn operate(
		&self,
		weight: usize,
		start: impl Future<Output = Result<OperationStartedResult, RuntimeFailure>> + Send + 'static,
	) -> Result<Items, HubError> {
		let result = self.operation(weight, start).await;
		if let Err(error) = &result {
			warn!(block = ?self.block.hash, %error, "a follow hub operation failed");
		}
		result
	}

	async fn operation(
		&self,
		weight: usize,
		start: impl Future<Output = Result<OperationStartedResult, RuntimeFailure>> + Send + 'static,
	) -> Result<Items, HubError> {
		let state = &self.hub.shared.state;
		let mut running = self.hub.slots(self.generation, weight).await?;
		// The request outlives a dropped read, so its operation is still stopped.
		let (sender, started) = oneshot::channel();
		self.hub.runtime.spawner.spawn(async move {
			let started = start.await;
			if let Ok(OperationStartedResult::Started { operation_id }) = &started {
				running.operation_id = Some(operation_id.clone());
			}
			let _ = sender.send((started, running));
		});
		let Ok((started, mut running)) = started.await else { return Err(HubError::Stopped) };
		let operation_id = match started {
			Ok(OperationStartedResult::Started { operation_id }) => operation_id,
			// An unknown follow, or slots the hub did not know were taken.
			Ok(OperationStartedResult::LimitReached) => return Err(self.stale()),
			Err(failure) => return Err(self.failed(&failure)),
		};
		let (reader, end) = oneshot::channel();
		{
			let mut state = state.lock();
			if state.generation != self.generation {
				return Err(HubError::Stopped);
			}
			state.operations.entry(operation_id.clone()).or_default().reader = Some(reader);
			state.settle(&operation_id);
		}
		let end = end.await.unwrap_or(Err(HubError::Stopped));
		running.operation_id = None;
		end
	}

	/// What a failed request to start an operation means for this lease.
	fn failed(&self, failure: &RuntimeFailure) -> HubError {
		let reason = failure.reason();
		// The node no longer holds the pinned block, or the connection is gone.
		if reason.contains("-32801") || failure.kind() == RuntimeFailureKind::Unavailable {
			return self.stale();
		}
		if self.hub.shared.state.lock().generation != self.generation {
			return HubError::Stopped;
		}
		HubError::Failed(reason)
	}

	/// Stops the follow this lease found stale.
	fn stale(&self) -> HubError {
		self.hub.shared.state.lock().stop(self.generation);
		self.tell(Command::Reopen(self.generation));
		HubError::Stopped
	}
}

/// The spec version of a runtime the follow reported and could read.
fn spec_version(runtime: Option<RuntimeType>) -> Option<u32> {
	match runtime? {
		RuntimeType::Valid(spec) => Some(spec.spec_version),
		RuntimeType::Invalid { .. } => None,
	}
}

fn follow_id(generation: u64) -> String {
	format!("core-follow-hub-{generation}")
}

/// One follow, as the hub's task addresses it.
struct Follow {
	runtime: ChainRuntime,
	hub: Arc<Shared>,
	generation: u64,
}

impl Follow {
	fn genesis(&self) -> Vec<u8> {
		self.hub.genesis.as_bytes().to_vec()
	}

	fn unpin(&self, hashes: Vec<H256>) {
		if hashes.is_empty() {
			return;
		}
		let request = RemoteChainHeadUnpinRequest {
			genesis_hash: self.genesis(),
			follow_subscription_id: follow_id(self.generation),
			hashes: hashes.iter().map(|hash| hash.as_bytes().to_vec()).collect(),
		};
		let (runtime, hub) = (self.runtime.clone(), self.hub.clone());
		self.runtime.spawner.spawn(async move {
			let _ = hub.bounded(DEADLINE, runtime.remote_chain_head_unpin(request)).await;
		});
	}

	/// The number of the block with `hash`, from its header.
	async fn number_of(&self, hash: H256) -> Result<u64, String> {
		let request = RemoteChainHeadHeaderRequest {
			genesis_hash: self.genesis(),
			follow_subscription_id: follow_id(self.generation),
			hash: hash.as_bytes().to_vec(),
		};
		let response = self
			.hub
			.bounded(DEADLINE, self.runtime.remote_chain_head_header(request))
			.await
			.ok_or("the node did not answer chainHead_v1_header")?
			.map_err(|failure| failure.reason())?;
		let header = response.header.ok_or("the node no longer knows the follow")?;
		let header = SubstrateHeader::<H256>::decode(&mut &header[..])
			.map_err(|error| format!("undecodable header: {error}"))?;
		Ok(header.number)
	}

	/// Applies one follow event, or says why the follow has to stop.
	async fn on_event(&self, event: Event) -> Result<(), String> {
		// Only the newest `initialized` block stays pinned. The hub numbers it
		// from its header and every later block from its parent.
		let initialized = match &event {
			Event::Initialized { finalized_block_hashes, .. } => {
				let mut hashes: Vec<H256> =
					finalized_block_hashes.iter().map(|hash| H256::from_slice(hash)).collect();
				let newest = hashes.pop().ok_or("initialized named no block")?;
				let number = self.number_of(newest).await?;
				self.unpin(hashes.clone());
				Some((HashAndNumber { hash: newest, number }, hashes))
			},
			_ => None,
		};
		let now = self.hub.timer.now();
		let mut state = self.hub.state.lock();
		if state.generation != self.generation {
			return Err("a read found the follow stale".into());
		}
		match event {
			Event::Initialized { finalized_block_runtime, .. } => {
				let (newest, older) = initialized.ok_or("initialized went unread")?;
				for (behind, hash) in older.iter().rev().enumerate() {
					if let Some(number) = newest.number.checked_sub(behind as u64 + 1) {
						state.finalized_hashes.insert(number, *hash);
					}
				}
				state.unpinned.extend(older);
				state.finalized_hashes.insert(newest.number, newest.hash);
				let spec_version = spec_version(finalized_block_runtime);
				let block = Block { number: newest.number, spec_version, leases: 0, done_at: None };
				state.blocks.insert(newest.hash, block);
				state.set_head(WatchedHead::Finalized, newest);
			},
			Event::NewBlock { block_hash, parent_block_hash, new_runtime } => {
				let parent = state.block(&parent_block_hash)?;
				let inherited = state.blocks.get(&parent.hash).and_then(|block| block.spec_version);
				let spec_version = new_runtime.map_or(inherited, |runtime| spec_version(Some(runtime)));
				let block = Block { number: parent.number + 1, spec_version, leases: 0, done_at: None };
				state.blocks.insert(H256::from_slice(&block_hash), block);
			},
			Event::BestBlockChanged { best_block_hash } => {
				let best = state.block(&best_block_hash)?;
				state.set_head(WatchedHead::Best, best);
			},
			Event::Finalized { finalized_block_hashes, pruned_block_hashes } => {
				for hash in &finalized_block_hashes {
					let finalized = state.block(hash)?;
					state.finalized_hashes.insert(finalized.number, finalized.hash);
					state.set_head(WatchedHead::Finalized, finalized);
				}
				while state.finalized_hashes.len() > REMEMBERED_BLOCKS {
					state.finalized_hashes.pop_first();
				}
				let finalized = state.finalized.ok_or("finalized before initialized")?;
				if state.best.is_some_and(|best| best.number < finalized.number) {
					state.set_head(WatchedHead::Best, finalized);
				}
				for (hash, block) in &mut state.blocks {
					let done = block.number < finalized.number ||
						pruned_block_hashes.iter().any(|pruned| pruned == hash.as_bytes());
					if done && block.done_at.is_none() {
						block.done_at = Some(now);
					}
				}
			},
			Event::OperationBodyDone { operation_id, value } => {
				let extrinsics = value.into_iter().map(|extrinsic| (Vec::new(), extrinsic));
				state.end(operation_id, extrinsics.collect(), Ok(()));
			},
			Event::OperationCallDone { operation_id, output } => {
				state.end(operation_id, vec![(Vec::new(), output)], Ok(()));
			},
			Event::OperationStorageItems { operation_id, items } => {
				let values = items.into_iter().filter_map(|item| Some((item.key, item.value?)));
				state.operations.entry(operation_id).or_default().items.extend(values);
			},
			Event::OperationStorageDone { operation_id } => {
				state.end(operation_id, Vec::new(), Ok(()));
			},
			Event::OperationInaccessible { operation_id } => {
				state.end(operation_id, Vec::new(), Err(HubError::Inaccessible));
			},
			Event::OperationError { operation_id, error } => {
				state.end(operation_id, Vec::new(), Err(HubError::Failed(error)));
			},
			Event::OperationWaitingForContinue { operation_id } => {
				let error = HubError::Failed("the node paused a read of values".into());
				state.end(operation_id, Vec::new(), Err(error));
			},
			Event::Stop => return Err("the node stopped the follow".into()),
		}
		state.changed();
		let unpinned = state.sweep(now);
		drop(state);
		self.unpin(unpinned);
		Ok(())
	}

	/// Applies one command, or says why the follow has to stop.
	fn on_command(&self, command: Command) -> Result<(), String> {
		match command {
			Command::Release(generation, hash) if generation == self.generation => {
				let mut state = self.hub.state.lock();
				if let Some(block) = state.blocks.get_mut(&hash) {
					block.leases = block.leases.saturating_sub(1);
				}
				let unpinned = state.sweep(self.hub.timer.now());
				drop(state);
				self.unpin(unpinned);
			},
			Command::StopOperation(generation, id, weight) if generation == self.generation => {
				self.hub.state.lock().operations.remove(&id);
				let request = RemoteChainHeadStopOperationRequest {
					genesis_hash: self.genesis(),
					follow_subscription_id: follow_id(self.generation),
					operation_id: id.clone(),
				};
				let (runtime, hub) = (self.runtime.clone(), self.hub.clone());
				self.runtime.spawner.spawn(async move {
					let stop = runtime.remote_chain_head_stop_operation(request);
					let _ = hub.bounded(DEADLINE, stop).await;
					let mut state = hub.state.lock();
					// An event that crossed the stop recorded the operation again.
					if state.generation == generation {
						state.operations.remove(&id);
					}
					state.free(generation, weight);
				});
			},
			Command::Reopen(generation) if generation == self.generation => {
				return Err("a read found the follow stale".into());
			},
			_ => {},
		}
		Ok(())
	}
}

/// The hub's task: keeps one follow open for as long as the hub lives.
async fn drive(
	shared: Weak<Shared>,
	runtime: ChainRuntime,
	mut commands: mpsc::UnboundedReceiver<Command>,
) {
	let mut backoff = Backoff::new(FIRST_REOPEN_PAUSE, LONGEST_REOPEN_PAUSE);
	loop {
		let Some(hub) = shared.upgrade() else { return };
		let (timer, generation) = (hub.timer.clone(), hub.state.lock().generation);
		let request = RemoteChainHeadFollowRequest {
			genesis_hash: hub.genesis.as_bytes().to_vec(),
			with_runtime: true,
		};
		drop(hub);
		let mut events = runtime.remote_chain_head_follow(follow_id(generation), request);
		let opened_at = timer.now();
		loop {
			let next = select(events.next(), commands.next()).await;
			let Some(hub) = shared.upgrade() else { return };
			let follow = Follow { runtime: runtime.clone(), hub, generation };
			let handled = match next {
				Either::Left((Some(Ok(event)), _)) => follow.on_event(event).await,
				Either::Left((Some(Err(failure)), _)) => Err(failure.reason()),
				Either::Left((None, _)) => Err("the follow ended".into()),
				Either::Right((Some(command), _)) => follow.on_command(command),
				Either::Right((None, _)) => return,
			};
			if let Err(why) = handled {
				follow.hub.state.lock().stop(generation);
				warn!(chain = ?follow.hub.genesis, %why, "the follow hub's follow stopped");
				break;
			}
		}
		drop(events);
		// The pause grows while follows keep stopping soon after they open.
		if timer.now().saturating_sub(opened_at) >= DEADLINE {
			backoff.reset();
		}
		timer.sleep(backoff.next_pause()).await;
	}
}
