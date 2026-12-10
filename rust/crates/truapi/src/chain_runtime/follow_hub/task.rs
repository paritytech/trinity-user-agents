//! The task that owns a hub's follow.
//!
//! It opens the follow and reopens it after every stop, keeps the block
//! record, starts and ends every operation, and unpins. Nothing else sends on
//! the follow, so the task's own counts are the whole of what the node holds
//! for it. Each follow is one generation, and nothing of an older generation
//! is sent on a newer follow.
//!
//! The task never waits on one request: every request and pause it starts
//! goes into `pending`, and its answer comes back as a [`Done`] beside the
//! follow's events and the handles' commands.

use core::{
	future::Future, iter, mem, ops::ControlFlow, sync::atomic::Ordering, task::Poll, time::Duration,
};
use std::{
	collections::{HashMap, VecDeque},
	sync::Arc,
};

use futures::{
	FutureExt, StreamExt,
	channel::{mpsc, oneshot},
	future::{BoxFuture, poll_fn},
	stream::{BoxStream, FuturesUnordered},
};
use parity_scale_codec::Decode;
use subxt::{
	config::substrate::{SubstrateConfig, SubstrateHeader},
	utils::H256,
};
use subxt_rpcs::{
	ChainHeadRpcMethods, Error as RpcError,
	client::{RpcClient, rpc_params},
	methods::chain_head::{
		FollowEvent, MethodResponse, RuntimeEvent, StorageQuery, StorageQueryType,
		StorageResultType,
	},
};
use tracing::{debug, warn};

use super::{
	At, Command, FOLLOW_HUB, Granted, HubError, ReadKind, ReadOutput, ReadRequest, Shared,
	WeakChainRuntime,
	blocks::{Blocks, Resolved},
};
use crate::{
	chain::{HashAndNumber, Heads, WatchedHead},
	chain_runtime::{RuntimeFailure, RuntimeFailureKind, TruapiRpcConfig, is_transport_loss},
	host_rpc_client::HostRpcClient,
	time::Backoff,
};

/// Operations the hub runs at once on its follow, below the 16 a node
/// guarantees. Each key of a storage read takes one.
const SLOTS: usize = 12;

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

/// One open follow, with its heads known.
struct Follow {
	events: FollowEvents,
	client: HostRpcClient,
	/// The connection's chain config, whose metadata cache Subxt reads too.
	config: SubstrateConfig,
	on: OnFollow,
}

/// What a request on a follow is sent with.
#[derive(Clone)]
struct OnFollow {
	/// The subscription id every request on the follow names.
	id: String,
	rpc: RpcClient,
	methods: ChainHeadRpcMethods<TruapiRpcConfig>,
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
	/// A follow whose `initialized` event named `newest` after the `older`
	/// blocks.
	Live {
		follow: Box<Follow>,
		older: Vec<H256>,
		newest: HashAndNumber,
		parent: H256,
		spec_version: Option<u32>,
	},
}

/// An answer to a request made on a follow.
enum Answer {
	Unpin(Result<(), RpcError>),
	Start {
		read: u64,
		result: Result<MethodResponse, RpcError>,
	},
	Continue {
		operation_id: String,
		result: Result<(), RpcError>,
	},
	/// The node answered a `stopOperation`, which frees `slots`.
	StopOperation {
		slots: usize,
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
			queue: VecDeque::new(),
			starting: HashMap::new(),
			running: HashMap::new(),
			held: HashMap::new(),
			node_full: false,
		}
	}
}

/// One operation the task runs for a read.
struct Operation {
	/// The id of the read it answers.
	id: u64,
	hash: H256,
	kind: ReadKind,
	/// Who gets the answer. `None` once answered or once the caller left.
	reply: Option<oneshot::Sender<Result<ReadOutput, HubError>>>,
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
		self.reply.as_ref().is_none_or(oneshot::Sender::is_canceled)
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

/// What a follow event says about one operation.
enum OperationEvent {
	StorageItems(Vec<(Vec<u8>, Vec<u8>)>),
	WaitingForContinue,
	StorageDone,
	Ended(Result<ReadOutput, HubError>),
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
					Answer::Unpin(result) => self.on_unpin(result),
					Answer::Start { read, result } => self.on_start(read, result),
					Answer::Continue { operation_id, result } => {
						self.on_continue(&operation_id, result);
					},
					Answer::StopOperation { slots } => {
						self.operations.free += slots;
						self.operations.node_full = false;
					},
				}
			},
		}
		ControlFlow::Continue(())
	}

	/// Whether the follow of `generation` is the one open.
	fn is_live(&self, generation: u64) -> bool {
		matches!(self.state, State::Live(_)) && self.generation == generation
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

	/// Sends a request on the open follow. Its answer comes back as a
	/// [`Done`] of the follow's generation.
	fn request<Sent>(&mut self, send: impl FnOnce(OnFollow) -> Sent)
	where
		Sent: Future<Output = Answer> + Send + 'static,
	{
		let State::Live(follow) = &self.state else { return };
		let generation = self.generation;
		let answer = send(follow.on.clone());
		self.pending
			.push(answer.map(move |answer| Done::OnFollow { generation, answer }).boxed());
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
			Opened::Failed(reason) => {
				// The readers of the heads hear of it at once. A waiting lease
				// keeps its deadline, which the next open may still meet.
				warn!(genesis = ?self.genesis, "the hub could not open its follow: {reason}");
				let error = HubError::Unavailable(reason);
				for waiter in self.current_waiters.drain(..) {
					let _ = waiter.send(Err(error.clone()));
				}
				self.subscribers.clear();
				self.pause();
			},
			Opened::Live { follow, older, newest, parent, spec_version } => {
				self.generation += 1;
				self.backoff.reset();
				self.state = State::Live(*follow);
				if !older.is_empty() {
					self.unpin(older);
				}
				self.blocks.initialized(newest, parent, spec_version);
				self.report_first_heads();
			},
		}
		ControlFlow::Continue(())
	}

	/// Reports the heads of a follow that has just opened. A node sends the
	/// blocks above its finalized one right after `initialized`, so they have
	/// been delivered by now and the first heads count them.
	fn report_first_heads(&mut self) {
		let State::Live(follow) = &mut self.state else { return };
		let delivered: Vec<_> =
			iter::from_fn(|| follow.events.next().now_or_never().flatten()).collect();
		// A best block the node named with `initialized` is published as that
		// event is taken below, in place of the finalized block as best.
		let names_best = delivered
			.iter()
			.any(|item| matches!(item, Ok(FollowEvent::BestBlockChanged(_))));
		if let Some(heads) = self.blocks.heads() {
			self.publish(WatchedHead::Finalized, heads.finalized);
			if !names_best {
				self.publish(WatchedHead::Best, heads.best);
			}
		}
		for item in delivered {
			self.on_follow(Some(item));
		}
		if let Some(heads) = self.blocks.heads() {
			for waiter in self.current_waiters.drain(..) {
				let _ = waiter.send(Ok(heads));
			}
		}
	}

	/// Ends the current follow and everything on it, then reopens after the
	/// backoff. Its blocks are dropped without an unpin, since the node no
	/// longer holds the follow or is about to be told to drop it.
	fn end_generation(&mut self, why: &str) {
		if !matches!(self.state, State::Live(_)) {
			return;
		}
		let generation = self.generation;
		warn!(genesis = ?self.genesis, generation, "the hub's follow stopped: {why}");
		// Recorded before any read hears of it, so a run that sees its
		// operation fail always finds the stop.
		self.shared.stopped.store(generation, Ordering::SeqCst);
		let Operations { queue, starting, running, .. } = mem::take(&mut self.operations);
		let operations =
			queue.into_iter().chain(starting.into_values()).chain(running.into_values());
		for operation in operations {
			if let Some(reply) = operation.reply {
				let _ = reply.send(Err(HubError::Stopped));
			}
		}
		self.blocks.end_generation();
		self.leases.clear();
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
		if !matches!(self.state, State::Live(_)) {
			return;
		}
		match event {
			FollowEvent::Stop => self.end_generation("the node stopped it"),
			FollowEvent::Initialized(_) => {},
			FollowEvent::NewBlock(block) => {
				let announced = block.new_runtime.map(spec_version);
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
		}
	}

	/// Sends `head` to every reader of the heads of `kind`, and forgets the
	/// readers that are gone.
	fn publish(&mut self, kind: WatchedHead, head: HashAndNumber) {
		self.subscribers.retain(|subscriber| {
			subscriber.kind != kind || subscriber.sink.unbounded_send(head).is_ok()
		});
	}

	/// Answers every waiting lease the record can now decide.
	fn grant_leases(&mut self) {
		let follow = match &self.state {
			State::Live(follow) => Some(follow),
			_ => None,
		};
		let generation = self.generation;
		for waiter in mem::take(&mut self.waiters) {
			match self.blocks.resolve(waiter.at) {
				Resolved::Wait => self.waiters.push(waiter),
				Resolved::Unknown => {
					let _ = waiter.reply.send(Err(HubError::UnknownBlock));
				},
				Resolved::Pinned(block) => {
					let Some(follow) = follow else {
						self.waiters.push(waiter);
						continue;
					};
					// A caller that leaves after this sends a release for the
					// lease, as it does for one it holds.
					let spec_version = self.blocks.spec_version(block.hash);
					let config = follow.config.clone();
					let granted = Granted { generation, block, spec_version, config };
					if waiter.reply.send(Ok(granted)).is_ok() {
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
		self.request(|on| async move {
			let params = rpc_params![&on.id, hashes];
			Answer::Unpin(on.rpc.request::<()>("chainHead_v1_unpin", params).await)
		});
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
		let operation = Operation { id, hash, kind, reply: Some(reply), items: HashMap::new() };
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
	}

	/// Starts queued operations, first in first out, while slots are free.
	fn start_operations(&mut self) {
		if !matches!(self.state, State::Live(_)) {
			return;
		}
		while !self.operations.node_full {
			let Some(next) = self.operations.queue.front() else { break };
			if !next.abandoned() && next.slots() > self.operations.free {
				break;
			}
			let Some(operation) = self.operations.queue.pop_front() else { break };
			if operation.abandoned() {
				continue;
			}
			self.operations.free -= operation.slots();
			let (read, hash, kind) = (operation.id, operation.hash, operation.kind.clone());
			self.request(|on| start(on, read, hash, kind));
			self.operations.starting.insert(read, operation);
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
				self.operations.free += operation.slots();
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
				self.operations.free += operation.slots();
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
			OperationEvent::WaitingForContinue => {
				return self.request(|on| async move {
					let result = on.methods.chainhead_v1_continue(&on.id, &operation_id).await;
					Answer::Continue { operation_id, result }
				});
			},
			OperationEvent::StorageDone => Ok(operation.storage_values()),
			OperationEvent::Ended(result) => result,
		};
		self.end_operation(&operation_id, result);
	}

	/// Answers a running operation and frees its slots.
	fn end_operation(&mut self, operation_id: &str, result: Result<ReadOutput, HubError>) {
		let Some(mut operation) = self.operations.running.remove(operation_id) else { return };
		self.operations.held.remove(operation_id);
		self.operations.free += operation.slots();
		self.operations.node_full = false;
		self.answer(&mut operation, result);
	}

	fn answer(&self, operation: &mut Operation, result: Result<ReadOutput, HubError>) {
		if let Err(error) = &result {
			debug!(
				genesis = ?self.genesis,
				read = operation.describe(),
				"a hub read failed: {error}"
			);
		}
		if let Some(reply) = operation.reply.take() {
			let _ = reply.send(result);
		}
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
		let slots = operation.slots();
		self.request(|on| async move {
			// Any answer means the node has let go of the operation.
			let _ = on.methods.chainhead_v1_stop_operation(&on.id, &operation_id).await;
			Answer::StopOperation { slots }
		});
	}

	/// Whether `error` is the follow's connection closing, which ends its
	/// stream too.
	fn connection_lost(&self, error: &RpcError) -> bool {
		is_transport_loss(error) &&
			matches!(&self.state, State::Live(follow) if follow.client.is_closed())
	}
}

/// Opens a follow on the core connection to `genesis`, which `connection_for`
/// replaces when the last one closed, and reads the header that numbers the
/// newest block of its `initialized` event. Every later block is numbered
/// from its parent.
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
	let rpc = RpcClient::new(client.clone());
	let methods = ChainHeadRpcMethods::<TruapiRpcConfig>::new(rpc.clone());
	let failed = |reason: &str| Opened::Failed(reason.to_string());
	let mut events = match methods.chainhead_v1_follow(true).await {
		Ok(events) => events,
		Err(error) => return failed(&error.to_string()),
	};
	let Some(id) = events.subscription_id().map(str::to_string) else {
		return failed("the follow came without a subscription id");
	};
	let initialized = match events.next().await {
		Some(Ok(FollowEvent::Initialized(initialized))) => initialized,
		Some(Err(error)) => return failed(&error.to_string()),
		_ => return failed("the follow did not start with its initialized event"),
	};
	let Some((newest, older)) = initialized.finalized_block_hashes.split_last() else {
		return failed("its initialized event named no block");
	};
	let header = match methods.chainhead_v1_header(&id, *newest).await {
		Ok(Some(header)) => SubstrateHeader::<H256>::decode(&mut &header.0[..]),
		Ok(None) => return failed("the node has no header for its newest block"),
		Err(error) => return failed(&format!("its newest block's header read failed: {error}")),
	};
	let Ok(header) = header else {
		return failed("its newest block's header is unreadable");
	};
	Opened::Live {
		follow: Box::new(Follow {
			events: events.fuse().boxed(),
			client,
			config,
			on: OnFollow { id, rpc, methods },
		}),
		older: older.to_vec(),
		newest: HashAndNumber { hash: *newest, number: header.number },
		parent: header.parent_hash,
		spec_version: initialized.finalized_block_runtime.and_then(spec_version),
	}
}

/// The request that starts the operation of the read `read`.
async fn start(on: OnFollow, read: u64, hash: H256, kind: ReadKind) -> Answer {
	let result = match &kind {
		ReadKind::Storage(keys) => {
			let items = keys.iter().map(|key| StorageQuery {
				key: key.as_slice(),
				query_type: StorageQueryType::Value,
			});
			on.methods.chainhead_v1_storage(&on.id, hash, items, None).await
		},
		ReadKind::Call { function, arguments } => {
			on.methods.chainhead_v1_call(&on.id, hash, function, arguments).await
		},
		ReadKind::Body => on.methods.chainhead_v1_body(&on.id, hash).await,
	};
	Answer::Start { read, result }
}

/// The spec version of the runtime a follow event announces, when the node
/// could read it.
fn spec_version(runtime: RuntimeEvent) -> Option<u32> {
	match runtime {
		RuntimeEvent::Valid(valid) => Some(valid.spec.spec_version),
		RuntimeEvent::Invalid(_) => None,
	}
}
