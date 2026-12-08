//! The task that owns a hub's follow.
//!
//! It opens the follow and reopens it after every stop, keeps the block
//! record, starts and ends every operation, scans the finalized blocks its
//! holds ask for, and unpins. Nothing else sends on the follow, so the task's
//! own counts are the whole of what the node holds for it. Each follow is one
//! generation, and nothing of an older generation is sent on a newer follow.
//!
//! The task never waits on one request: every request and pause it starts
//! goes into `pending`, and its answer comes back as a [`Done`] beside the
//! follow's events and the handles' commands.

use core::{mem, ops::ControlFlow, task::Poll, time::Duration};
use std::{
	collections::{HashMap, VecDeque},
	sync::{Arc, atomic::Ordering},
};

use futures::{
	FutureExt, StreamExt,
	channel::{mpsc, oneshot},
	future::{BoxFuture, poll_fn},
	stream::{BoxStream, FuturesUnordered},
};
use parity_scale_codec::{Compact, Decode, Encode};
use sp_crypto_hashing::blake2_256;
use subxt::{
	ArcMetadata, Metadata,
	config::{
		Config,
		substrate::{SubstrateConfig, SubstrateHeader},
	},
	ext::frame_metadata::RuntimeMetadataPrefixed,
	utils::H256,
};
use subxt_rpcs::{
	ChainHeadRpcMethods, Error as RpcError,
	client::{RpcClient, rpc_params},
	methods::chain_head::{
		FollowEvent, FollowSubscription, Initialized, MethodResponse, RuntimeEvent, StorageQuery,
		StorageQueryType, StorageResultType,
	},
};
use tracing::{debug, warn};

use super::{
	At, Command, DEADLINE, FOLLOW_HUB, Granted, HubError, ReadKind, ReadOutput, ReadRequest,
	Shared, WeakChainRuntime,
	blocks::{BlockRuntime, Blocks, Resolved, ScannedBlock},
	mismatched_answer, system_events_key,
};
use crate::{
	chain::{HashAndNumber, Heads, WatchedHead},
	chain_runtime::{
		RawHeader, RuntimeFailure, RuntimeFailureKind, TruapiRpcConfig, is_transport_loss,
	},
	host_rpc_client::HostRpcClient,
	time::Backoff,
};

/// Operations the hub runs at once on its follow, below the 16 a node
/// guarantees. Each key of a storage read takes one.
const SLOTS: usize = 12;

/// The slots scan reads take at most, so a burst of finalized blocks leaves
/// the rest to the core's own reads.
const SCAN_SLOTS: usize = 6;

/// How long a block stays pinned after it is finalized past or pruned, for
/// the readers already on their way to it.
const UNPIN_AFTER: Duration = Duration::from_secs(10);

/// The pause before the first reopen, doubling up to the longest.
const FIRST_REOPEN_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_REOPEN_PAUSE: Duration = Duration::from_secs(30);

/// The JSON-RPC error of a block the follow does not pin.
const BLOCK_NOT_PINNED: i32 = -32801;

type FollowEvents = BoxStream<'static, Result<FollowEvent<H256>, RpcError>>;

/// One hub's follow, block record and operations.
pub struct Task {
	genesis: H256,
	runtime: WeakChainRuntime,
	shared: Arc<Shared>,
	commands: mpsc::UnboundedReceiver<Command>,
	/// Every request and pause in flight.
	pending: FuturesUnordered<BoxFuture<'static, Done>>,
	state: State,
	/// The number of the newest follow opened.
	generation: u64,
	backoff: Backoff,
	blocks: Blocks,
	/// Leases asked for that the follow cannot grant yet.
	waiters: Vec<LeaseWaiter>,
	/// The block of each lease held on the current follow, by lease id.
	leases: HashMap<u64, H256>,
	/// Callers waiting for the heads of a follow that has reported none yet.
	current_waiters: Vec<oneshot::Sender<Result<Heads, HubError>>>,
	subscribers: Vec<Subscriber>,
	operations: Operations,
	/// The metadata downloads in flight, by spec version.
	downloads: HashMap<u32, Download>,
	/// The scans in flight on the current follow, by block.
	scans: HashMap<H256, Scan>,
}

/// Where the hub is with its follow.
enum State {
	/// No follow, and nothing has asked for one since the last was refused.
	Idle,
	/// A connection and a follow are being opened.
	Opening,
	/// The pause before the next open.
	Paused,
	/// A follow is open.
	Live(Follow),
}

/// One open follow.
struct Follow {
	generation: u64,
	/// The subscription id every request on the follow names.
	id: String,
	events: FollowEvents,
	client: HostRpcClient,
	rpc: RpcClient,
	methods: ChainHeadRpcMethods<TruapiRpcConfig>,
	/// The connection's chain config, whose metadata cache Subxt reads too.
	config: SubstrateConfig,
	stage: Stage,
}

/// How far a follow has come.
enum Stage {
	/// `initialized` has not arrived.
	Opened,
	/// The header that numbers the newest `initialized` block is being read.
	/// The events arriving meanwhile are held, since a block is numbered from
	/// its parent.
	Numbering { hash: H256, runtime: BlockRuntime, held: Vec<FollowEvent<H256>> },
	/// The heads are known and leases are granted.
	Ready,
}

/// What woke the task.
enum Input {
	Done(Done),
	Follow(Option<Result<FollowEvent<H256>, RpcError>>),
	Command(Command),
	/// Every handle on the hub is gone.
	Closed,
}

/// The end of something the task started.
enum Done {
	Opened(Opened),
	/// The pause before an open is over.
	Reopen,
	/// An answer on the follow of `generation`.
	OnFollow {
		generation: u64,
		answer: Answer,
	},
}

/// How an open ended.
enum Opened {
	/// The runtime was dropped.
	Gone,
	/// The host refused the connection, as it will the next.
	Refused(RuntimeFailure),
	/// The node could not be reached, or it refused or failed the follow.
	Failed(String),
	Live {
		client: HostRpcClient,
		config: SubstrateConfig,
		follow: FollowSubscription<H256>,
	},
}

/// An answer to a request made on a follow, or the end of a pause taken on
/// it.
enum Answer {
	Header(Result<Option<RawHeader>, RpcError>),
	/// The pause before the header is read again is over.
	HeaderPause,
	Unpin(Result<(), RpcError>),
	Start {
		read: u64,
		result: Result<MethodResponse, RpcError>,
	},
	Continue {
		operation_id: String,
		result: Result<(), RpcError>,
	},
	/// The node answered a `stopOperation`, which frees `slots`, taken by a
	/// scan read when `scan`.
	StopOperation {
		slots: usize,
		scan: bool,
	},
	/// The scan `scan` has run for the length of the deadline.
	ScanDeadline {
		scan: u64,
	},
	/// The download `download` of the metadata of `spec_version` has run for
	/// the length of the deadline.
	DownloadDeadline {
		spec_version: u32,
		download: u64,
	},
}

/// A lease the follow cannot grant yet.
struct LeaseWaiter {
	id: u64,
	at: At,
	reply: oneshot::Sender<Result<Granted, HubError>>,
}

/// One reader of the heads of `kind`.
struct Subscriber {
	kind: WatchedHead,
	sink: mpsc::UnboundedSender<HashAndNumber>,
}

/// The operations of the current follow, from queued to ended.
struct Operations {
	/// Slots no operation holds.
	free: usize,
	/// Slots the operations of scans hold.
	scanning: usize,
	/// Operations waiting for slots, first in first out.
	queue: VecDeque<Operation>,
	/// Operations whose start request the node has not answered, by read id.
	starting: HashMap<u64, Operation>,
	/// Operations the node is running, by its operation id.
	running: HashMap<String, Operation>,
	/// Events that arrived for an operation id no start reply has named yet.
	held: HashMap<String, Vec<OperationEvent>>,
	/// Whether the node refused a start for lack of room. Nothing more is
	/// started until one of the hub's operations ends.
	node_full: bool,
}

impl Default for Operations {
	fn default() -> Self {
		Self {
			free: SLOTS,
			scanning: 0,
			queue: VecDeque::new(),
			starting: HashMap::new(),
			running: HashMap::new(),
			held: HashMap::new(),
			node_full: false,
		}
	}
}

impl Operations {
	/// Takes the slots of `operation`.
	fn take(&mut self, operation: &Operation) {
		self.free -= operation.slots();
		if operation.scan {
			self.scanning += operation.slots();
		}
	}

	/// Frees `slots`, which a scan read held when `scan`.
	fn free(&mut self, slots: usize, scan: bool) {
		self.free += slots;
		if scan {
			self.scanning = self.scanning.saturating_sub(slots);
		}
	}
}

/// One operation the task runs for a read.
struct Operation {
	/// The id of the read it answers.
	id: u64,
	hash: H256,
	kind: ReadKind,
	/// Whether a scan asked for it, which counts it against the scan slots.
	scan: bool,
	/// Who gets the answer. `None` once answered or once the caller left.
	reply: Option<ReplyTo>,
	/// The storage values the node has sent so far, by key.
	items: HashMap<Vec<u8>, Vec<u8>>,
}

impl Operation {
	/// The slots the operation holds while the node knows it.
	fn slots(&self) -> usize {
		match &self.kind {
			ReadKind::Storage(keys) => keys.len(),
			ReadKind::Call { .. } | ReadKind::Body => 1,
		}
	}

	/// Whether nobody waits for the answer any more.
	fn abandoned(&self) -> bool {
		match &self.reply {
			Some(ReplyTo::Caller(reply)) => reply.is_canceled(),
			Some(ReplyTo::Download { .. } | ReplyTo::Scan) => false,
			None => true,
		}
	}

	/// The value of each key of a finished storage read, in the order asked.
	fn storage_values(&self) -> ReadOutput {
		let ReadKind::Storage(keys) = &self.kind else { return ReadOutput::Storage(Vec::new()) };
		ReadOutput::Storage(keys.iter().map(|key| self.items.get(key).cloned()).collect())
	}

	/// What the operation reads, for the log.
	fn describe(&self) -> &str {
		match &self.kind {
			ReadKind::Storage(_) => "storage",
			ReadKind::Call { function, .. } => function,
			ReadKind::Body => "body",
		}
	}
}

/// Who gets an operation's answer.
enum ReplyTo {
	/// The lease that asked.
	Caller(oneshot::Sender<Result<ReadOutput, HubError>>),
	/// The metadata download of `spec_version`, at `step`.
	Download { spec_version: u32, step: DownloadStep },
	/// The scan of the block the operation reads.
	Scan,
}

/// What a follow event says about one operation.
enum OperationEvent {
	StorageItems(Vec<(Vec<u8>, Vec<u8>)>),
	WaitingForContinue,
	StorageDone,
	Ended(Result<ReadOutput, HubError>),
}

/// One scan of a finalized block: its body and its events, read on a lease
/// the task holds until both are in or either failed.
struct Scan {
	id: u64,
	block: HashAndNumber,
	spec_version: Option<u32>,
	extrinsics: Option<Vec<H256>>,
	events: Option<Vec<u8>>,
	/// Readers of the block waiting for the scan to end.
	readers: Vec<oneshot::Sender<Option<Arc<ScannedBlock>>>>,
}

/// One download of a runtime's metadata, shared by every reader of it.
struct Download {
	id: u64,
	/// The block the download reads at, leased until it ends.
	hash: H256,
	waiters: Vec<oneshot::Sender<Result<ArcMetadata, HubError>>>,
}

/// The runtime call a metadata download is waiting on.
#[derive(Clone, Copy)]
enum DownloadStep {
	/// `Metadata_metadata_versions`.
	Versions,
	/// `Metadata_metadata_at_version`, for the highest stable version.
	AtVersion,
	/// `Metadata_metadata`, for a runtime that lists no versions.
	Legacy,
}

impl Task {
	/// The task of the hub for `genesis`, with no follow until a handle asks
	/// for one.
	pub fn new(
		genesis: H256,
		runtime: WeakChainRuntime,
		shared: Arc<Shared>,
		commands: mpsc::UnboundedReceiver<Command>,
	) -> Self {
		Self {
			genesis,
			runtime,
			shared,
			commands,
			pending: FuturesUnordered::new(),
			state: State::Idle,
			generation: 0,
			backoff: Backoff::new(FIRST_REOPEN_PAUSE, LONGEST_REOPEN_PAUSE),
			blocks: Blocks::default(),
			waiters: Vec::new(),
			leases: HashMap::new(),
			current_waiters: Vec::new(),
			subscribers: Vec::new(),
			operations: Operations::default(),
			downloads: HashMap::new(),
			scans: HashMap::new(),
		}
	}

	/// Serves the hub until its runtime is dropped or every handle is gone.
	/// Returning drops the follow, which unfollows.
	pub async fn run(mut self) {
		loop {
			let input = self.next_input().await;
			if self.runtime.is_gone() {
				return;
			}
			match input {
				Input::Closed => return,
				Input::Command(command) => self.on_command(command),
				Input::Follow(item) => self.on_follow(item),
				Input::Done(done) => {
					if self.on_done(done).is_break() {
						return;
					}
				},
			}
			self.start_operations();
			self.grant_leases();
		}
	}

	async fn next_input(&mut self) -> Input {
		poll_fn(|context| {
			if let Poll::Ready(Some(done)) = self.pending.poll_next_unpin(context) {
				return Poll::Ready(Input::Done(done));
			}
			if let State::Live(follow) = &mut self.state &&
				let Poll::Ready(item) = follow.events.poll_next_unpin(context)
			{
				return Poll::Ready(Input::Follow(item));
			}
			self.commands
				.poll_next_unpin(context)
				.map(|command| command.map_or(Input::Closed, Input::Command))
		})
		.await
	}

	fn on_command(&mut self, command: Command) {
		match command {
			Command::Lease { id, at, reply } => {
				self.want_follow();
				self.waiters.push(LeaseWaiter { id, at, reply });
			},
			Command::Release { id } => match self.leases.remove(&id) {
				Some(hash) => self.blocks.release_lease(hash),
				None => self.waiters.retain(|waiter| waiter.id != id),
			},
			Command::Read(request) => self.on_read(request),
			Command::Abandon { id } => self.abandon(id),
			Command::Metadata { generation, hash, reply } => {
				self.on_metadata(generation, hash, reply);
			},
			Command::Current { reply } => {
				self.want_follow();
				// Heads are answered from a live follow alone: the last
				// follow's are behind the chain by however long it has been
				// gone.
				match self.blocks.heads() {
					Some(heads) => {
						let _ = reply.send(Ok(heads));
					},
					None => {
						self.current_waiters.retain(|waiter| !waiter.is_canceled());
						self.current_waiters.push(reply);
					},
				}
			},
			Command::AtHeight { number, reply } => {
				self.want_follow();
				let _ = reply.send(self.blocks.at_height(number));
			},
			Command::NumberOf { hash, reply } => {
				let _ = reply.send(self.blocks.number_of(hash));
			},
			Command::NoteFinalized(block) => self.blocks.note_finalized(block),
			Command::Heads { kind, sink } => {
				self.want_follow();
				if let Some(head) = self.blocks.head(kind) {
					let _ = sink.unbounded_send(head);
				}
				self.subscribers.retain(|subscriber| !subscriber.sink.is_closed());
				self.subscribers.push(Subscriber { kind, sink });
			},
			Command::Hold { id, reply } => {
				self.want_follow();
				self.blocks.hold(id);
				self.scan_finalized_head();
				// A caller that left sends a release behind this, as for a
				// hold it holds.
				let _ = reply.send(());
			},
			Command::UpdateHold { id, from, until } => {
				self.blocks.update_hold(id, from, until);
				self.scan_finalized_head();
			},
			Command::ReleaseHold { id } => self.blocks.release_hold(id),
			Command::Scanned { hash, reply } => match self.scans.get_mut(&hash) {
				Some(scan) => scan.readers.push(reply),
				None => {
					let _ = reply.send(self.blocks.scanned(hash));
				},
			},
			Command::MetadataFor { spec_version, reply } => {
				self.on_metadata_for(spec_version, reply);
			},
		}
	}

	fn on_done(&mut self, done: Done) -> ControlFlow<()> {
		match done {
			Done::Opened(opened) => return self.on_opened(opened),
			Done::Reopen => {
				if matches!(self.state, State::Paused) {
					self.open();
				}
			},
			Done::OnFollow { generation, answer } => {
				if !self.is_live(generation) {
					return ControlFlow::Continue(());
				}
				match answer {
					Answer::Header(result) => {
						self.hold_delivered_events();
						if self.is_live(generation) {
							self.on_header(result);
						}
					},
					Answer::HeaderPause => self.read_header(),
					Answer::Unpin(result) => self.on_unpin(result),
					Answer::Start { read, result } => self.on_start(read, result),
					Answer::Continue { operation_id, result } => {
						self.on_continue(&operation_id, result);
					},
					Answer::StopOperation { slots, scan } => {
						self.operations.free(slots, scan);
						self.operations.node_full = false;
					},
					Answer::ScanDeadline { scan } => self.on_scan_deadline(scan),
					Answer::DownloadDeadline { spec_version, download } => {
						self.on_download_deadline(spec_version, download);
					},
				}
			},
		}
		ControlFlow::Continue(())
	}

	/// Whether the follow of `generation` is the one open.
	fn is_live(&self, generation: u64) -> bool {
		matches!(&self.state, State::Live(follow) if follow.generation == generation)
	}

	/// Opens the follow unless one is open or on its way.
	fn want_follow(&mut self) {
		if matches!(self.state, State::Idle) {
			self.open();
		}
	}

	fn open(&mut self) {
		self.state = State::Opening;
		let runtime = self.runtime.clone();
		let genesis = self.genesis;
		self.pending
			.push(async move { Done::Opened(open(runtime, genesis).await) }.boxed());
	}

	/// Opens again after the next pause of the backoff.
	fn pause(&mut self) {
		self.state = State::Paused;
		let pause = self.shared.timer.sleep(self.backoff.next_pause());
		self.pending.push(pause.map(|()| Done::Reopen).boxed());
	}

	fn on_opened(&mut self, opened: Opened) -> ControlFlow<()> {
		match opened {
			Opened::Gone => return ControlFlow::Break(()),
			Opened::Refused(failure) => {
				warn!(genesis = ?self.genesis, "the host refused the hub a connection: {failure}");
				let error = HubError::Refused(failure);
				for waiter in self.waiters.drain(..) {
					let _ = waiter.reply.send(Err(error.clone()));
				}
				for waiter in self.current_waiters.drain(..) {
					let _ = waiter.send(Err(error.clone()));
				}
				self.subscribers.clear();
				self.state = State::Idle;
			},
			Opened::Failed(reason) => self.open_failed(&reason),
			Opened::Live { client, config, follow } => {
				let Some(id) = follow.subscription_id().map(str::to_string) else {
					self.open_failed("the follow came without a subscription id");
					return ControlFlow::Continue(());
				};
				self.generation += 1;
				let rpc = RpcClient::new(client.clone());
				self.state = State::Live(Follow {
					generation: self.generation,
					id,
					events: follow.boxed(),
					client,
					methods: ChainHeadRpcMethods::new(rpc.clone()),
					rpc,
					config,
					stage: Stage::Opened,
				});
			},
		}
		ControlFlow::Continue(())
	}

	/// Takes an open that failed for `reason`: the readers of the heads hear
	/// of it at once, and the open is tried again after the backoff. A waiting
	/// lease keeps its deadline, which the next open may still meet.
	fn open_failed(&mut self, reason: &str) {
		warn!(genesis = ?self.genesis, "the hub could not open its follow: {reason}");
		let error = HubError::Unavailable(reason.to_string());
		for waiter in self.current_waiters.drain(..) {
			let _ = waiter.send(Err(error.clone()));
		}
		self.subscribers.clear();
		self.pause();
	}

	/// Ends the current follow and everything on it, then reopens after the
	/// backoff. Its blocks are dropped without an unpin, since the node no
	/// longer holds the follow or is about to be told to drop it.
	fn end_generation(&mut self, why: &str) {
		if !matches!(self.state, State::Live(_)) {
			return;
		}
		let State::Live(follow) = mem::replace(&mut self.state, State::Paused) else { return };
		let generation = follow.generation;
		warn!(genesis = ?self.genesis, generation, "the hub's follow stopped: {why}");
		// Recorded before any read hears of it, so a run that sees its
		// operation fail always finds the stop.
		self.shared.stopped.store(generation, Ordering::SeqCst);
		for (_, download) in self.downloads.drain() {
			for waiter in download.waiters {
				let _ = waiter.send(Err(HubError::Stopped));
			}
		}
		let Operations { queue, starting, running, .. } = mem::take(&mut self.operations);
		let operations =
			queue.into_iter().chain(starting.into_values()).chain(running.into_values());
		for operation in operations {
			if let Some(ReplyTo::Caller(reply)) = operation.reply {
				let _ = reply.send(Err(HubError::Stopped));
			}
		}
		for (_, scan) in self.scans.drain() {
			for reader in scan.readers {
				let _ = reader.send(None);
			}
		}
		self.blocks.end_generation();
		self.leases.clear();
		drop(follow);
		self.pause();
	}

	fn on_follow(&mut self, item: Option<Result<FollowEvent<H256>, RpcError>>) {
		match item {
			None => self.end_generation("its stream ended"),
			Some(Err(error)) => self.end_generation(&format!("its stream failed: {error}")),
			Some(Ok(event)) => {
				self.on_event(event);
				self.unpin_due();
			},
		}
	}

	fn on_event(&mut self, event: FollowEvent<H256>) {
		if matches!(event, FollowEvent::Stop) {
			return self.end_generation("the node stopped it");
		}
		let State::Live(follow) = &mut self.state else { return };
		match &mut follow.stage {
			Stage::Opened => {
				if let FollowEvent::Initialized(initialized) = event {
					self.on_initialized(initialized);
				}
			},
			Stage::Numbering { held, .. } => held.push(event),
			Stage::Ready => self.on_block_event(event),
		}
	}

	/// Unpins every `initialized` hash but the newest, and reads the newest
	/// one's header for its number.
	fn on_initialized(&mut self, initialized: Initialized<H256>) {
		self.backoff.reset();
		let Some((newest, older)) = initialized.finalized_block_hashes.split_last() else {
			return self.end_generation("its initialized event named no block");
		};
		if !older.is_empty() {
			self.unpin(older.to_vec());
		}
		let runtime = initialized.finalized_block_runtime.map_or(BlockRuntime::Unknown, runtime);
		if let State::Live(follow) = &mut self.state {
			follow.stage = Stage::Numbering { hash: *newest, runtime, held: Vec::new() };
		}
		self.read_header();
	}

	fn read_header(&mut self) {
		let State::Live(follow) = &self.state else { return };
		let Stage::Numbering { hash, .. } = &follow.stage else { return };
		let (methods, follow_id, generation, hash) =
			(follow.methods.clone(), follow.id.clone(), follow.generation, *hash);
		self.pending.push(
			async move {
				let result = methods.chainhead_v1_header(&follow_id, hash).await;
				Done::OnFollow { generation, answer: Answer::Header(result) }
			}
			.boxed(),
		);
	}

	/// Takes every event the follow has already delivered. A node sends the
	/// blocks above its finalized one right after `initialized`, so they are
	/// held with it by the time the header is answered, and the first heads
	/// the hub reports count them.
	fn hold_delivered_events(&mut self) {
		while let State::Live(follow) = &mut self.state {
			let Some(item) = follow.events.next().now_or_never() else { return };
			self.on_follow(item);
		}
	}

	/// Starts the record from the numbered block, then takes the events held
	/// while its header was read.
	fn on_header(&mut self, result: Result<Option<RawHeader>, RpcError>) {
		let State::Live(follow) = &mut self.state else { return };
		let generation = follow.generation;
		let header = match result {
			Ok(Some(header)) => header,
			Ok(None) => {
				let pause = self.shared.timer.sleep(self.backoff.next_pause());
				let answer = Answer::HeaderPause;
				self.pending
					.push(pause.map(move |()| Done::OnFollow { generation, answer }).boxed());
				return;
			},
			Err(error) => {
				return self
					.end_generation(&format!("its newest block's header read failed: {error}"));
			},
		};
		let (number, parent) = match SubstrateHeader::<H256>::decode(&mut &header.0[..]) {
			Ok(header) => (header.number, header.parent_hash),
			Err(error) => {
				return self
					.end_generation(&format!("its newest block's header is unreadable: {error}"));
			},
		};
		if !matches!(follow.stage, Stage::Numbering { .. }) {
			return;
		}
		let Stage::Numbering { hash, runtime, held } =
			mem::replace(&mut follow.stage, Stage::Ready)
		else {
			return;
		};
		self.blocks.initialized(HashAndNumber { hash, number }, parent, runtime);
		self.scan_finalized_head();
		// A best block the node named with `initialized` is published as that
		// event is taken below, in place of the finalized block as best.
		let names_best = held.iter().any(|event| matches!(event, FollowEvent::BestBlockChanged(_)));
		if let Some(heads) = self.blocks.heads() {
			self.publish(WatchedHead::Finalized, heads.finalized);
			if !names_best {
				self.publish(WatchedHead::Best, heads.best);
			}
		}
		for event in held {
			self.on_event(event);
		}
		if let Some(heads) = self.blocks.heads() {
			for waiter in self.current_waiters.drain(..) {
				let _ = waiter.send(Ok(heads));
			}
		}
		self.unpin_due();
	}

	/// An event of a follow whose heads are known.
	fn on_block_event(&mut self, event: FollowEvent<H256>) {
		match event {
			FollowEvent::NewBlock(block) => {
				let announced = block.new_runtime.map(runtime);
				let parent = block.parent_block_hash;
				if self.blocks.new_block(block.block_hash, parent, announced).is_none() {
					self.end_generation("it reported a block with an unknown parent");
				}
			},
			FollowEvent::BestBlockChanged(best) => {
				match self.blocks.best_changed(best.best_block_hash) {
					Some(head) => self.publish(WatchedHead::Best, head),
					None => {
						warn!(
							genesis = ?self.genesis,
							"the hub's follow named an unknown best block"
						);
					},
				}
			},
			FollowEvent::Finalized(finalized) => {
				let now = self.shared.timer.now();
				let Some(heads) = self.blocks.finalized(
					&finalized.finalized_block_hashes,
					&finalized.pruned_block_hashes,
					now,
				) else {
					return self.end_generation("it finalized a block it never reported");
				};
				for head in heads {
					self.publish(WatchedHead::Finalized, head);
					self.scan(head);
				}
			},
			FollowEvent::OperationBodyDone(done) => {
				let extrinsics = done.value.into_iter().map(|bytes| bytes.0).collect();
				let ended = OperationEvent::Ended(Ok(ReadOutput::Body(extrinsics)));
				self.on_operation_event(done.operation_id, ended);
			},
			FollowEvent::OperationCallDone(done) => {
				let ended = OperationEvent::Ended(Ok(ReadOutput::Call(done.output.0)));
				self.on_operation_event(done.operation_id, ended);
			},
			FollowEvent::OperationStorageItems(items) => {
				let values = items
					.items
					.into_iter()
					.filter_map(|item| match item.result {
						StorageResultType::Value(value) => Some((item.key.0, value.0)),
						_ => None,
					})
					.collect();
				self.on_operation_event(items.operation_id, OperationEvent::StorageItems(values));
			},
			FollowEvent::OperationWaitingForContinue(operation) => {
				self.on_operation_event(operation.operation_id, OperationEvent::WaitingForContinue);
			},
			FollowEvent::OperationStorageDone(operation) => {
				self.on_operation_event(operation.operation_id, OperationEvent::StorageDone);
			},
			FollowEvent::OperationInaccessible(operation) => {
				let ended = OperationEvent::Ended(Err(HubError::Inaccessible));
				self.on_operation_event(operation.operation_id, ended);
			},
			FollowEvent::OperationError(error) => {
				let ended = OperationEvent::Ended(Err(HubError::Failed(error.error)));
				self.on_operation_event(error.operation_id, ended);
			},
			FollowEvent::Initialized(_) | FollowEvent::Stop => {},
		}
	}

	/// Sends `head` to every reader of the heads of `kind`, and forgets the
	/// readers that are gone.
	fn publish(&mut self, kind: WatchedHead, head: HashAndNumber) {
		self.subscribers.retain(|subscriber| {
			subscriber.kind != kind || subscriber.sink.unbounded_send(head).is_ok()
		});
	}

	/// Grants every waiting lease the follow can now decide.
	fn grant_leases(&mut self) {
		let State::Live(follow) = &self.state else { return };
		let generation = follow.generation;
		for waiter in mem::take(&mut self.waiters) {
			match self.blocks.resolve(waiter.at) {
				Resolved::Wait => self.waiters.push(waiter),
				Resolved::Unknown => {
					let _ = waiter.reply.send(Err(HubError::UnknownBlock));
				},
				Resolved::Pinned(block) => {
					// A caller that leaves after this sends a release for the
					// lease, as it does for one it holds.
					let spec_version = self.blocks.spec_version(block.hash);
					if waiter.reply.send(Ok(Granted { generation, block, spec_version })).is_ok() {
						self.blocks.lease(block.hash);
						self.leases.insert(waiter.id, block.hash);
					}
				},
			}
		}
	}

	/// Unpins every block finalized past or pruned long enough ago that no
	/// lease holds.
	fn unpin_due(&mut self) {
		let due = self.blocks.take_due(self.shared.timer.now(), UNPIN_AFTER);
		if !due.is_empty() {
			self.unpin(due);
		}
	}

	/// Unpins `hashes` in one request, which the typed method cannot make.
	fn unpin(&mut self, hashes: Vec<H256>) {
		let State::Live(follow) = &self.state else { return };
		let (rpc, follow_id, generation) =
			(follow.rpc.clone(), follow.id.clone(), follow.generation);
		self.pending.push(
			async move {
				let params = rpc_params![follow_id, hashes];
				let result = rpc.request::<()>("chainHead_v1_unpin", params).await;
				Done::OnFollow { generation, answer: Answer::Unpin(result) }
			}
			.boxed(),
		);
	}

	/// A batch unpin is all or nothing, so a node that refuses one disagrees
	/// with the record. A transport failure ends the follow's stream instead.
	fn on_unpin(&mut self, result: Result<(), RpcError>) {
		if let Err(error) = result &&
			!is_transport_loss(&error)
		{
			self.end_generation(&format!("the node refused an unpin: {error}"));
		}
	}

	fn on_read(&mut self, request: ReadRequest) {
		// A read of an older follow is dropped, which its lease hears as a
		// stop.
		if !self.is_live(request.generation) {
			return;
		}
		let ReadRequest { id, hash, kind, reply, .. } = request;
		let reply = Some(ReplyTo::Caller(reply));
		self.enqueue(Operation { id, hash, kind, scan: false, reply, items: HashMap::new() });
	}

	fn enqueue(&mut self, operation: Operation) {
		let operations = &self.operations;
		if operations.node_full ||
			!operations.queue.is_empty() ||
			operations.free < operation.slots()
		{
			debug!(
				genesis = ?self.genesis,
				read = operation.describe(),
				"a hub read waits for a slot"
			);
		}
		self.operations.queue.push_back(operation);
		self.start_operations();
	}

	/// Starts queued operations, first in first out, while slots are free. A
	/// scan read that would take the scans past their slots is passed over,
	/// and keeps its place.
	fn start_operations(&mut self) {
		let State::Live(follow) = &self.state else { return };
		let mut position = 0;
		while !self.operations.node_full {
			let Some(next) = self.operations.queue.get(position) else { break };
			if next.abandoned() {
				self.operations.queue.remove(position);
				continue;
			}
			if next.scan && self.operations.scanning + next.slots() > SCAN_SLOTS {
				position += 1;
				continue;
			}
			if next.slots() > self.operations.free {
				break;
			}
			let Some(operation) = self.operations.queue.remove(position) else { break };
			self.operations.take(&operation);
			self.pending.push(start(follow, &operation));
			self.operations.starting.insert(operation.id, operation);
		}
	}

	fn on_start(&mut self, read: u64, result: Result<MethodResponse, RpcError>) {
		let Some(mut operation) = self.operations.starting.remove(&read) else { return };
		match result {
			Ok(MethodResponse::Started(started)) => {
				if let Some(discarded) = started.discarded_items.filter(|discarded| *discarded > 0)
				{
					let reason =
						format!("the node discarded {discarded} of the read's storage items");
					self.answer(&mut operation, Err(HubError::Failed(reason)));
				}
				if operation.abandoned() {
					self.stop_operation(started.operation_id, &operation);
				} else {
					let held = self.operations.held.remove(&started.operation_id);
					self.operations.running.insert(started.operation_id.clone(), operation);
					for event in held.into_iter().flatten() {
						self.on_operation_event(started.operation_id.clone(), event);
					}
				}
			},
			Ok(MethodResponse::LimitReached) => {
				self.operations.free(operation.slots(), operation.scan);
				let none_in_flight = self.operations.free == SLOTS;
				if none_in_flight || !operation.abandoned() {
					self.operations.queue.push_front(operation);
				}
				if none_in_flight {
					// With the hub this far below the node's limit, only a
					// follow the node has forgotten is refused outright.
					return self
						.end_generation("the node refused an operation with no other running");
				}
				self.operations.node_full = true;
			},
			Err(error) => {
				self.operations.free(operation.slots(), operation.scan);
				self.operations.node_full = false;
				if self.connection_lost(&error) {
					self.operations.queue.push_front(operation);
					return self.end_generation(&format!("its connection closed: {error}"));
				}
				let error = match &error {
					RpcError::User(error) if error.code == BLOCK_NOT_PINNED => {
						HubError::UnknownBlock
					},
					error => HubError::Failed(error.to_string()),
				};
				self.answer(&mut operation, Err(error));
			},
		}
		if self.operations.starting.is_empty() {
			self.operations.held.clear();
		}
	}

	fn on_operation_event(&mut self, operation_id: String, event: OperationEvent) {
		let Some(operation) = self.operations.running.get_mut(&operation_id) else {
			// The node may send an operation's events before the reply that
			// names it.
			if !self.operations.starting.is_empty() {
				self.operations.held.entry(operation_id).or_default().push(event);
			}
			return;
		};
		let result = match event {
			OperationEvent::StorageItems(items) => return operation.items.extend(items),
			OperationEvent::WaitingForContinue => return self.continue_operation(operation_id),
			OperationEvent::StorageDone => Ok(operation.storage_values()),
			OperationEvent::Ended(result) => result,
		};
		self.end_operation(&operation_id, result);
	}

	/// Answers a running operation and frees its slots.
	fn end_operation(&mut self, operation_id: &str, result: Result<ReadOutput, HubError>) {
		let Some(mut operation) = self.operations.running.remove(operation_id) else { return };
		self.operations.held.remove(operation_id);
		self.operations.free(operation.slots(), operation.scan);
		self.operations.node_full = false;
		self.answer(&mut operation, result);
	}

	fn answer(&mut self, operation: &mut Operation, result: Result<ReadOutput, HubError>) {
		if let Err(error) = &result {
			debug!(
				genesis = ?self.genesis,
				read = operation.describe(),
				"a hub read failed: {error}"
			);
		}
		match operation.reply.take() {
			Some(ReplyTo::Caller(reply)) => {
				let _ = reply.send(result);
			},
			Some(ReplyTo::Download { spec_version, step }) => {
				self.on_download_step(spec_version, step, result);
			},
			Some(ReplyTo::Scan) => self.on_scan_read(operation.hash, result),
			None => {},
		}
	}

	fn continue_operation(&mut self, operation_id: String) {
		let State::Live(follow) = &self.state else { return };
		let (methods, follow_id, generation) =
			(follow.methods.clone(), follow.id.clone(), follow.generation);
		self.pending.push(
			async move {
				let result = methods.chainhead_v1_continue(&follow_id, &operation_id).await;
				Done::OnFollow { generation, answer: Answer::Continue { operation_id, result } }
			}
			.boxed(),
		);
	}

	fn on_continue(&mut self, operation_id: &str, result: Result<(), RpcError>) {
		let Err(error) = result else { return };
		if self.connection_lost(&error) {
			return self.end_generation(&format!("its connection closed: {error}"));
		}
		self.end_operation(operation_id, Err(HubError::Failed(error.to_string())));
	}

	/// Stops the operation of a read nobody waits for. Its slots stay taken
	/// until the node answers, since it holds them until then.
	fn abandon(&mut self, read: u64) {
		let operations = &mut self.operations;
		if let Some(position) = operations.queue.iter().position(|operation| operation.id == read) {
			operations.queue.remove(position);
		} else if let Some(operation) = operations.starting.get_mut(&read) {
			operation.reply = None;
		} else if let Some(operation_id) =
			operations.running.iter().find_map(|(operation_id, operation)| {
				(operation.id == read).then(|| operation_id.clone())
			}) && let Some(operation) = operations.running.remove(&operation_id)
		{
			self.stop_operation(operation_id, &operation);
		}
	}

	fn stop_operation(&mut self, operation_id: String, operation: &Operation) {
		self.operations.held.remove(&operation_id);
		let State::Live(follow) = &self.state else { return };
		let (methods, follow_id, generation) =
			(follow.methods.clone(), follow.id.clone(), follow.generation);
		let (slots, scan) = (operation.slots(), operation.scan);
		self.pending.push(
			async move {
				// Any answer means the node has let go of the operation.
				let _ = methods.chainhead_v1_stop_operation(&follow_id, &operation_id).await;
				Done::OnFollow { generation, answer: Answer::StopOperation { slots, scan } }
			}
			.boxed(),
		);
	}

	/// Scans the current follow's finalized block, as when a hold starts to
	/// want it.
	fn scan_finalized_head(&mut self) {
		if let Some(head) = self.blocks.head(WatchedHead::Finalized) {
			self.scan(head);
		}
	}

	/// Reads the body and the events of the finalized block `block` into the
	/// scan record, when a hold wants it and the record lacks it. The block is
	/// leased here, in the step that reports it, so it stays pinned until
	/// both reads end.
	fn scan(&mut self, block: HashAndNumber) {
		if !self.blocks.holds_want(block.number) ||
			self.scans.contains_key(&block.hash) ||
			self.blocks.scanned(block.hash).is_some()
		{
			return;
		}
		let State::Live(follow) = &self.state else { return };
		let generation = follow.generation;
		if self.blocks.runtime(block.hash).is_none() {
			return;
		}
		let spec_version = self.blocks.spec_version(block.hash);
		self.blocks.lease(block.hash);
		let id = self.shared.next_id();
		let scan =
			Scan { id, block, spec_version, extrinsics: None, events: None, readers: Vec::new() };
		self.scans.insert(block.hash, scan);
		let deadline = self.shared.timer.sleep(DEADLINE);
		let answer = Answer::ScanDeadline { scan: id };
		self.pending
			.push(deadline.map(move |()| Done::OnFollow { generation, answer }).boxed());
		for kind in [ReadKind::Body, ReadKind::Storage(vec![system_events_key()])] {
			self.enqueue(Operation {
				id: self.shared.next_id(),
				hash: block.hash,
				kind,
				scan: true,
				reply: Some(ReplyTo::Scan),
				items: HashMap::new(),
			});
		}
	}

	/// Takes one read of the scan of `hash`, and records the block once both
	/// are in. A failed read ends the scan with the block left out.
	fn on_scan_read(&mut self, hash: H256, result: Result<ReadOutput, HubError>) {
		let Some(scan) = self.scans.get_mut(&hash) else { return };
		match result {
			Ok(ReadOutput::Body(extrinsics)) => {
				let hashes = extrinsics.iter().map(|extrinsic| H256(blake2_256(extrinsic)));
				scan.extrinsics = Some(hashes.collect());
			},
			Ok(ReadOutput::Storage(mut values)) => {
				scan.events = Some(values.pop().flatten().unwrap_or_default());
			},
			Ok(ReadOutput::Call(_)) | Err(_) => return self.end_scan(hash),
		}
		if scan.extrinsics.is_some() && scan.events.is_some() {
			self.end_scan(hash);
		}
	}

	/// Ends the scan `scan` if it still runs, with its block left out.
	fn on_scan_deadline(&mut self, scan: u64) {
		let overdue = self.scans.values().find(|running| running.id == scan);
		if let Some(hash) = overdue.map(|scan| scan.block.hash) {
			warn!(genesis = ?self.genesis, block = ?hash, "a hub scan ran past its deadline");
			self.end_scan(hash);
		}
	}

	/// Ends the scan of `hash`: records the block when both reads are in,
	/// stops the read still running when not, releases its lease and answers
	/// the readers that waited.
	fn end_scan(&mut self, hash: H256) {
		let Some(scan) = self.scans.remove(&hash) else { return };
		self.blocks.release_lease(hash);
		let Scan { block, spec_version, extrinsics, events, readers, .. } = scan;
		match (extrinsics, events) {
			(Some(extrinsics), Some(events)) => {
				let scanned = ScannedBlock { block, extrinsics, events, spec_version };
				self.blocks.record_scanned(scanned);
			},
			_ => self.abandon_reads(|operation| {
				operation.hash == hash && matches!(operation.reply, Some(ReplyTo::Scan))
			}),
		}
		let scanned = self.blocks.scanned(hash);
		for reader in readers {
			let _ = reader.send(scanned.clone());
		}
	}

	/// Stops every read `of` picks that is queued or running.
	fn abandon_reads(&mut self, of: impl Fn(&Operation) -> bool) {
		let operations = &self.operations;
		let reads: Vec<u64> = operations
			.queue
			.iter()
			.chain(operations.starting.values())
			.chain(operations.running.values())
			.filter(|operation| of(operation))
			.map(|operation| operation.id)
			.collect();
		for read in reads {
			self.abandon(read);
		}
	}

	/// Whether `error` is the follow's connection closing, which ends its
	/// stream too.
	fn connection_lost(&self, error: &RpcError) -> bool {
		is_transport_loss(error) &&
			matches!(&self.state, State::Live(follow) if follow.client.is_closed())
	}

	/// Answers with the metadata of the runtime at `hash` from the
	/// connection's cache, or joins or starts its one download.
	fn on_metadata(
		&mut self,
		generation: u64,
		hash: H256,
		reply: oneshot::Sender<Result<ArcMetadata, HubError>>,
	) {
		let State::Live(follow) = &self.state else { return };
		if follow.generation != generation {
			return;
		}
		let spec_version = match self.blocks.runtime(hash) {
			None => Err(HubError::UnknownBlock),
			Some(BlockRuntime::Invalid(error)) => {
				Err(HubError::Failed(format!("the block's runtime is invalid: {error}")))
			},
			Some(_) => self.blocks.spec_version(hash).ok_or_else(HubError::no_runtime),
		};
		let spec_version = match spec_version {
			Ok(spec_version) => spec_version,
			Err(error) => {
				let _ = reply.send(Err(error));
				return;
			},
		};
		self.metadata_at(spec_version, Some(hash), reply);
	}

	/// Answers with the metadata of the runtime with `spec_version`, read at
	/// a block the follow pins that runs it when it has to be downloaded.
	fn on_metadata_for(
		&mut self,
		spec_version: u32,
		reply: oneshot::Sender<Result<ArcMetadata, HubError>>,
	) {
		if !matches!(self.state, State::Live(_)) {
			let _ = reply.send(Err(HubError::Stopped));
			return;
		}
		let at = self.blocks.pinned_with_spec_version(spec_version);
		self.metadata_at(spec_version, at, reply);
	}

	/// Answers with the metadata of `spec_version` from the connection's
	/// cache, or joins its download, or starts one at the pinned block `at`.
	fn metadata_at(
		&mut self,
		spec_version: u32,
		at: Option<H256>,
		reply: oneshot::Sender<Result<ArcMetadata, HubError>>,
	) {
		let State::Live(follow) = &self.state else { return };
		if let Some(metadata) = follow.config.metadata_for_spec_version(spec_version) {
			let _ = reply.send(Ok(metadata));
		} else if let Some(download) = self.downloads.get_mut(&spec_version) {
			download.waiters.push(reply);
		} else if let Some(hash) = at {
			let generation = follow.generation;
			self.blocks.lease(hash);
			let id = self.shared.next_id();
			self.downloads.insert(spec_version, Download { id, hash, waiters: vec![reply] });
			let deadline = self.shared.timer.sleep(DEADLINE);
			let answer = Answer::DownloadDeadline { spec_version, download: id };
			self.pending
				.push(deadline.map(move |()| Done::OnFollow { generation, answer }).boxed());
			self.download_call(spec_version, DownloadStep::Versions, Vec::new());
		} else {
			let reason = format!("the follow pins no block that runs spec version {spec_version}");
			let _ = reply.send(Err(HubError::Failed(reason)));
		}
	}

	/// Queues the runtime call of `step` for the download of `spec_version`.
	fn download_call(&mut self, spec_version: u32, step: DownloadStep, arguments: Vec<u8>) {
		let Some(download) = self.downloads.get(&spec_version) else { return };
		let function = match step {
			DownloadStep::Versions => "Metadata_metadata_versions",
			DownloadStep::AtVersion => "Metadata_metadata_at_version",
			DownloadStep::Legacy => "Metadata_metadata",
		};
		self.enqueue(Operation {
			id: self.shared.next_id(),
			hash: download.hash,
			kind: ReadKind::Call { function: function.to_string(), arguments },
			scan: false,
			reply: Some(ReplyTo::Download { spec_version, step }),
			items: HashMap::new(),
		});
	}

	/// Takes the answer to one call of a download: the highest stable version
	/// the runtime lists, then the metadata at it, or the unversioned
	/// metadata of a runtime that lists none.
	fn on_download_step(
		&mut self,
		spec_version: u32,
		step: DownloadStep,
		result: Result<ReadOutput, HubError>,
	) {
		let output = match (step, result) {
			(_, Ok(ReadOutput::Call(output))) => output,
			(_, Ok(_)) => return self.end_download(spec_version, Err(mismatched_answer())),
			(DownloadStep::Versions, Err(HubError::Failed(_))) => {
				return self.download_call(spec_version, DownloadStep::Legacy, Vec::new());
			},
			(_, Err(error)) => return self.end_download(spec_version, Err(error)),
		};
		match step {
			DownloadStep::Versions => match highest_stable_version(&output) {
				Some(version) => {
					self.download_call(spec_version, DownloadStep::AtVersion, version.encode());
				},
				None => self.download_call(spec_version, DownloadStep::Legacy, Vec::new()),
			},
			DownloadStep::AtVersion => {
				self.end_download(spec_version, metadata_at_version(&output))
			},
			DownloadStep::Legacy => self.end_download(spec_version, legacy_metadata(&output)),
		}
	}

	/// Ends the download `download` of `spec_version` if it still runs, with
	/// its call stopped and every reader of it told of the deadline.
	fn on_download_deadline(&mut self, spec_version: u32, download: u64) {
		if self.downloads.get(&spec_version).is_none_or(|running| running.id != download) {
			return;
		}
		self.abandon_reads(|operation| match operation.reply {
			Some(ReplyTo::Download { spec_version: of, .. }) => of == spec_version,
			_ => false,
		});
		self.end_download(spec_version, Err(HubError::Deadline));
	}

	/// Caches the metadata a download fetched and shares the outcome with
	/// every reader waiting on it.
	fn end_download(&mut self, spec_version: u32, result: Result<ArcMetadata, HubError>) {
		let Some(download) = self.downloads.remove(&spec_version) else { return };
		self.blocks.release_lease(download.hash);
		match &result {
			Ok(metadata) => {
				if let State::Live(follow) = &self.state {
					follow.config.set_metadata_for_spec_version(spec_version, metadata.clone());
				}
			},
			Err(error) => {
				warn!(
					genesis = ?self.genesis,
					spec_version,
					"the hub's metadata download failed: {error}"
				);
			},
		}
		for waiter in download.waiters {
			let _ = waiter.send(result.clone());
		}
	}
}

/// Opens a follow on the core connection to `genesis`, which `connection_for`
/// replaces when the last one closed.
async fn open(runtime: WeakChainRuntime, genesis: H256) -> Opened {
	let (client, config) = {
		let Some(runtime) = runtime.upgrade() else { return Opened::Gone };
		let connection = match runtime.connection_for(FOLLOW_HUB, genesis.as_bytes()).await {
			Ok(connection) => connection,
			Err(failure) if failure.kind() == RuntimeFailureKind::Unavailable => {
				return Opened::Failed(failure.to_string());
			},
			Err(failure) => return Opened::Refused(failure),
		};
		match connection.chain_config(FOLLOW_HUB) {
			Ok(config) => (connection.rpc_client.clone(), config),
			Err(failure) => return Opened::Refused(failure),
		}
	};
	let methods = ChainHeadRpcMethods::<TruapiRpcConfig>::new(RpcClient::new(client.clone()));
	match methods.chainhead_v1_follow(true).await {
		Ok(follow) => Opened::Live { client, config, follow },
		Err(error) => Opened::Failed(error.to_string()),
	}
}

/// The request that starts `operation` on `follow`.
fn start(follow: &Follow, operation: &Operation) -> BoxFuture<'static, Done> {
	let (methods, follow_id, generation) =
		(follow.methods.clone(), follow.id.clone(), follow.generation);
	let (read, hash, kind) = (operation.id, operation.hash, operation.kind.clone());
	async move {
		let result = match &kind {
			ReadKind::Storage(keys) => {
				let items = keys.iter().map(|key| StorageQuery {
					key: key.as_slice(),
					query_type: StorageQueryType::Value,
				});
				methods.chainhead_v1_storage(&follow_id, hash, items, None).await
			},
			ReadKind::Call { function, arguments } => {
				methods.chainhead_v1_call(&follow_id, hash, function, arguments).await
			},
			ReadKind::Body => methods.chainhead_v1_body(&follow_id, hash).await,
		};
		Done::OnFollow { generation, answer: Answer::Start { read, result } }
	}
	.boxed()
}

/// The runtime a follow event announces.
fn runtime(event: RuntimeEvent) -> BlockRuntime {
	match event {
		RuntimeEvent::Valid(valid) => BlockRuntime::Valid { spec_version: valid.spec.spec_version },
		RuntimeEvent::Invalid(invalid) => BlockRuntime::Invalid(invalid.error),
	}
}

/// The highest metadata version `Metadata_metadata_versions` lists, leaving
/// out the unstable one.
fn highest_stable_version(output: &[u8]) -> Option<u32> {
	let versions = Vec::<u32>::decode(&mut &*output).ok()?;
	versions.into_iter().filter(|version| *version != u32::MAX).max()
}

/// The metadata `Metadata_metadata_at_version` answered.
fn metadata_at_version(output: &[u8]) -> Result<ArcMetadata, HubError> {
	let answer = Option::<(Compact<u32>, RuntimeMetadataPrefixed)>::decode(&mut &*output)
		.map_err(|error| HubError::Failed(format!("undecodable runtime metadata: {error}")))?;
	let Some((_, metadata)) = answer else {
		return Err(HubError::Failed(
			"the runtime has no metadata at a version it lists".to_string(),
		));
	};
	usable_metadata(metadata)
}

/// The metadata `Metadata_metadata` answered.
fn legacy_metadata(output: &[u8]) -> Result<ArcMetadata, HubError> {
	let (_, metadata) = <(Compact<u32>, RuntimeMetadataPrefixed)>::decode(&mut &*output)
		.map_err(|error| HubError::Failed(format!("undecodable runtime metadata: {error}")))?;
	usable_metadata(metadata)
}

fn usable_metadata(metadata: RuntimeMetadataPrefixed) -> Result<ArcMetadata, HubError> {
	Metadata::try_from(metadata)
		.map(Arc::new)
		.map_err(|error| HubError::Failed(format!("unusable runtime metadata: {error}")))
}
