//! The json-rpc client of one chain connection that answers every item of a
//! `chainHead_v1_storage` read.
//!
//! A node starts only as many items of a read as the follow has free operation
//! slots for, and says how many it left out in `discardedItems`. This client
//! starts those items itself, one part after another as slots free up, and
//! reports every part under the operation id the caller holds. The caller sees
//! one operation that answers every item and ends with one
//! `operationStorageDone`, or with an `operationError` or
//! `operationInaccessible` when a part fails.

use core::{
	mem,
	pin::Pin,
	task::{Context, Poll},
};
use std::{
	collections::{HashMap, VecDeque},
	sync::{Arc, Mutex, MutexGuard},
};

use futures::{Stream, channel::mpsc, future::BoxFuture, stream::FuturesUnordered};
use serde_json::{Map, Value, json, value::RawValue};
use subxt_rpcs::{
	Error as RpcError,
	client::{RawRpcFuture, RawRpcSubscription, RpcClientT},
	methods::chain_head::{MethodResponse, MethodResponseStarted},
};

use super::runtime_call_client::RuntimeCallClient;

const FOLLOW: &str = "chainHead_v1_follow";
const STORAGE: &str = "chainHead_v1_storage";
const CONTINUE: &str = "chainHead_v1_continue";
const STOP_OPERATION: &str = "chainHead_v1_stopOperation";

const STORAGE_DONE: &str = "operationStorageDone";
const OPERATION_ERROR: &str = "operationError";
const OPERATION_INACCESSIBLE: &str = "operationInaccessible";

type EventStream = Pin<Box<dyn Stream<Item = Result<Box<RawValue>, RpcError>> + Send + 'static>>;

/// The json-rpc client of one chain connection that answers in full every
/// storage read sent through it.
///
/// Reads are completed on the follows opened through this client; storage
/// reads on any other follow pass through unchanged. The rest of a read is
/// started from the follow's event stream, so it progresses only while that
/// stream is polled. A read ends with one `operationStorageDone` once every
/// item is answered, or with an `operationError` or `operationInaccessible`
/// when a part fails. The node knows the later parts of a read under ids of
/// its own, so `chainHead_v1_continue` and `chainHead_v1_stopOperation` for a
/// read have to go through this client as well.
#[derive(Clone)]
pub struct StorageReadClient {
	node: RuntimeCallClient,
	follows: Arc<Mutex<HashMap<String, Follow>>>,
}

/// What the client tracks for one chainHead follow on its connection.
struct Follow {
	/// Storage replies from the node still on their way.
	replies_pending: usize,
	/// Operation ends of the kinds a storage operation ends with, which the
	/// node reported while a storage reply was on its way, in order. An end
	/// can arrive before the reply that names its operation, so each waits
	/// until a reply names its operation or no reply is pending. That includes
	/// an `operationError` or `operationInaccessible` of a body or call
	/// operation, since the event does not say which kind of operation ended.
	early_ends: Vec<EarlyEnd>,
	/// Reads the node started only part of, by the operation id the caller
	/// holds.
	reads: HashMap<String, PartialRead>,
	/// Node operations the client stopped for the caller, who never heard
	/// of them, so their events are dropped. Each is forgotten on its end, or
	/// once its stop is answered and the follow has taken every event the
	/// node sent before that.
	stopped: HashMap<String, Stop>,
	/// Hands events and freed slots back to the follow's event stream.
	replay: mpsc::UnboundedSender<Replay>,
}

/// How far the client's stop of a node operation has got.
enum Stop {
	Sent,
	/// The node answered, after every event of the operation it sent.
	Answered,
}

/// An operation end held back until the reply naming its operation arrives.
struct EarlyEnd {
	operation_id: String,
	event: Box<RawValue>,
}

/// A read the node started only part of.
struct PartialRead {
	block_hash: String,
	child_trie: Option<String>,
	part: Part,
}

/// Where the rest of a partial read stands.
enum Part {
	/// The node answers a part under `operation_id`, and `rest` are the items
	/// after it.
	Running { operation_id: String, rest: Vec<Value> },
	/// The client asked the node to start the next part and waits for its
	/// reply.
	Starting,
	/// The node had no slot for `rest`. The client asks again once an
	/// operation on the follow ends.
	WaitingForSlot { rest: Vec<Value> },
}

/// The next part of a partial read, for the node to start.
struct NextPart {
	caller_operation: String,
	block_hash: String,
	child_trie: Option<String>,
	items: Vec<Value>,
}

/// What the client hands back to a follow's event stream.
enum Replay {
	/// An operation end that was held back until its reply arrived.
	Event(Box<RawValue>),
	/// A node operation was stopped, which frees its slots without an event.
	SlotFreed,
}

/// Where an event reached the follow's event stream from.
enum Arrival {
	/// Straight from the node, so its operation may not be named yet.
	FromNode,
	/// Handed back once the reply naming its operation arrived.
	Replayed,
}

/// A follow event that belongs to an operation.
struct OperationEvent {
	/// The event as the node sent it.
	raw: Box<RawValue>,
	/// Its fields, to report it under another operation id.
	fields: Map<String, Value>,
	kind: String,
	operation_id: String,
}

/// What routing one operation event decided.
struct Routed {
	/// The event to pass on, under the operation id the caller holds.
	deliver: Option<Box<RawValue>>,
	/// Parts of partial reads for the node to start.
	next_parts: Vec<NextPart>,
}

/// What the node's reply to the next part of a read means for the caller.
enum PartOutcome {
	/// The read goes on, or waits for a slot.
	Settled,
	/// The read ends with an `operationError` carrying `error`.
	Failed { caller_operation: String, error: String },
	/// The caller stopped the read while this part was starting, so
	/// `node_operation`, which answers the part, is stopped too.
	Orphaned { node_operation: String },
}

/// A storage reply from the node still on its way.
///
/// Dropped before it is settled, as when the caller goes away, it gives the
/// reply up, so the operation ends it held back are passed on.
struct PendingReply<'client> {
	client: &'client StorageReadClient,
	follow: &'client str,
	settled: bool,
}

impl PendingReply<'_> {
	fn settle(mut self, operation_id: Option<&str>, read: Option<PartialRead>) {
		self.settled = true;
		self.client.settle_reply(self.follow, operation_id, read);
	}
}

impl Drop for PendingReply<'_> {
	fn drop(&mut self) {
		if !self.settled {
			self.client.settle_reply(self.follow, None, None);
		}
	}
}

/// A stop on its way to the node, of `node_operation` when the client stops a
/// part the caller knows under another id.
///
/// Dropped, once the node answers or when the caller gives the stop up, it
/// marks the stop answered and frees the operation's slots. A node that
/// stopped the operation sends nothing more for it, so waiting for its end
/// could leave it tracked for the rest of the follow.
struct StopInFlight<'client> {
	client: &'client StorageReadClient,
	follow: &'client str,
	node_operation: Option<String>,
}

impl Drop for StopInFlight<'_> {
	fn drop(&mut self) {
		if let Some(node_operation) = &self.node_operation {
			self.client.stop_answered(self.follow, node_operation);
		}
		self.client.slot_freed(self.follow);
	}
}

impl StorageReadClient {
	/// The client of the chain connection `node`.
	///
	/// Every request and subscription goes on to `node`, and only the storage
	/// reads on follows opened through this client are completed.
	pub fn new(node: RuntimeCallClient) -> Self {
		Self { node, follows: Arc::new(Mutex::new(HashMap::new())) }
	}

	async fn storage(&self, params: Option<Box<RawValue>>) -> Result<Box<RawValue>, RpcError> {
		let request: Option<(String, String, Vec<Value>, Option<String>)> =
			params.as_deref().and_then(|params| serde_json::from_str(params.get()).ok());
		let Some((follow, block_hash, items, child_trie)) = request else {
			return self.node.request_raw(STORAGE, params).await;
		};
		if self.with_follow(&follow, |state| state.replies_pending += 1).is_none() {
			return self.node.request_raw(STORAGE, params).await;
		}
		let pending = PendingReply { client: self, follow: &follow, settled: false };
		let reply = self.node.request_raw(STORAGE, params).await;
		let started = match reply.as_deref().ok().and_then(method_response) {
			Some(MethodResponse::Started(started)) => started,
			Some(MethodResponse::LimitReached) | None => {
				pending.settle(None, None);
				return reply;
			},
		};
		let operation_id = started.operation_id.clone();
		if started.discarded_items.unwrap_or_default() == 0 {
			pending.settle(Some(&operation_id), None);
			return reply;
		}
		let read = PartialRead { block_hash, child_trie, part: Part::started(started, items) };
		pending.settle(Some(&operation_id), Some(read));
		Ok(raw(&json!({"result": "started", "operationId": operation_id})))
	}

	/// Record the reply to a storage read the caller made: `operation_id` is
	/// the operation it started, if any, and `read` what is left of it when
	/// the node left items out.
	fn settle_reply(&self, follow: &str, operation_id: Option<&str>, read: Option<PartialRead>) {
		self.with_follow(follow, |state| {
			state.replies_pending -= 1;
			if let (Some(operation_id), Some(read)) = (operation_id, read) {
				state.reads.insert(operation_id.to_string(), read);
			}
			state.release_early_ends(operation_id);
		});
	}

	async fn continue_operation(
		&self,
		params: Option<Box<RawValue>>,
	) -> Result<Box<RawValue>, RpcError> {
		let target: Option<(String, String)> =
			params.as_deref().and_then(|params| serde_json::from_str(params.get()).ok());
		let Some((follow, operation_id)) = target else {
			return self.node.request_raw(CONTINUE, params).await;
		};
		let running = self
			.with_follow(&follow, |state| {
				let read = state.reads.get(&operation_id)?;
				read.running_operation().map(str::to_string)
			})
			.flatten();
		let params = match running {
			Some(running) => Some(raw(&json!([follow, running]))),
			None => params,
		};
		self.node.request_raw(CONTINUE, params).await
	}

	async fn stop_operation(
		&self,
		params: Option<Box<RawValue>>,
	) -> Result<Box<RawValue>, RpcError> {
		let target: Option<(String, String)> =
			params.as_deref().and_then(|params| serde_json::from_str(params.get()).ok());
		let Some((follow, operation_id)) = target else {
			return self.node.request_raw(STOP_OPERATION, params).await;
		};
		let part = self
			.with_follow(&follow, |state| {
				let read = state.reads.remove(&operation_id)?;
				if let Part::Running { operation_id: running, .. } = &read.part &&
					*running != operation_id
				{
					state.stopped.insert(running.clone(), Stop::Sent);
				}
				Some(read.part)
			})
			.flatten();
		let running = match part {
			None => None,
			Some(Part::Running { operation_id: running, .. }) => Some(running),
			Some(Part::Starting | Part::WaitingForSlot { .. }) => return Ok(raw(&Value::Null)),
		};
		let params = match &running {
			Some(running) => Some(raw(&json!([follow, running]))),
			None => params,
		};
		let _in_flight = StopInFlight { client: self, follow: &follow, node_operation: running };
		self.node.request_raw(STOP_OPERATION, params).await
	}

	async fn follow(
		&self,
		sub: &str,
		params: Option<Box<RawValue>>,
		unsub: &str,
	) -> Result<RawRpcSubscription, RpcError> {
		let subscription = self.node.subscribe_raw(sub, params, unsub).await?;
		let Some(id) = subscription.id.clone() else {
			return Ok(subscription);
		};
		let (replay, replayed) = mpsc::unbounded();
		self.follows().insert(id.clone(), Follow::new(replay));
		let events = FollowEvents {
			node: subscription.stream,
			replayed,
			starts: FuturesUnordered::new(),
			failed: VecDeque::new(),
			client: self.clone(),
			subscription: id.clone(),
		};
		Ok(RawRpcSubscription { stream: Box::pin(events), id: Some(id) })
	}

	/// Ask the node to start `part` on `follow`, and settle the read with its
	/// reply. Returns the event that ends the read when the node fails to.
	async fn start_next_part(&self, follow: &str, part: NextPart) -> Option<Box<RawValue>> {
		let params = raw(&json!([follow, part.block_hash, part.items, part.child_trie]));
		let reply = self.node.request_raw(STORAGE, Some(params)).await;
		match self.with_follow(follow, |state| state.part_started(part, reply))? {
			PartOutcome::Settled => None,
			PartOutcome::Failed { caller_operation, error } => Some(raw(&json!({
				"event": OPERATION_ERROR,
				"operationId": caller_operation,
				"error": error,
			}))),
			PartOutcome::Orphaned { node_operation } => {
				let params = raw(&json!([follow, node_operation]));
				let _in_flight =
					StopInFlight { client: self, follow, node_operation: Some(node_operation) };
				let _ = self.node.request_raw(STOP_OPERATION, Some(params)).await;
				None
			},
		}
	}

	fn stop_answered(&self, follow: &str, node_operation: &str) {
		self.with_follow(follow, |state| {
			if let Some(stop) = state.stopped.get_mut(node_operation) {
				*stop = Stop::Answered;
			}
		});
	}

	/// Tell the event stream of `follow` that a stopped node operation freed
	/// its slots, so reads waiting for one are asked again.
	fn slot_freed(&self, follow: &str) {
		self.with_follow(follow, |state| {
			let _ = state.replay.unbounded_send(Replay::SlotFreed);
		});
	}

	fn follows(&self) -> MutexGuard<'_, HashMap<String, Follow>> {
		self.follows.lock().expect("nothing panics while holding the follows")
	}

	fn with_follow<T>(&self, follow: &str, apply: impl FnOnce(&mut Follow) -> T) -> Option<T> {
		self.follows().get_mut(follow).map(apply)
	}
}

impl Follow {
	fn new(replay: mpsc::UnboundedSender<Replay>) -> Self {
		Self {
			replies_pending: 0,
			early_ends: Vec::new(),
			reads: HashMap::new(),
			stopped: HashMap::new(),
			replay,
		}
	}

	/// Whether no read is partial, no reply is on its way and no stopped
	/// operation can still send events, so the follow's events pass through
	/// untouched.
	fn is_idle(&self) -> bool {
		self.reads.is_empty() && self.replies_pending == 0 && self.stopped.is_empty()
	}

	/// The stopped operations whose stop the node answered.
	fn answered_stops(&self) -> Vec<String> {
		self.stopped
			.iter()
			.filter(|(_, stop)| matches!(stop, Stop::Answered))
			.map(|(node_operation, _)| node_operation.clone())
			.collect()
	}

	fn forget_stops(&mut self, node_operations: &[String]) {
		for node_operation in node_operations {
			self.stopped.remove(node_operation);
		}
	}

	/// Hand back the held ends of `settled`, the operation whose reply just
	/// arrived, and every held end once no reply is pending.
	fn release_early_ends(&mut self, settled: Option<&str>) {
		let release_all = self.replies_pending == 0;
		let (released, kept): (Vec<EarlyEnd>, Vec<EarlyEnd>) = mem::take(&mut self.early_ends)
			.into_iter()
			.partition(|end| release_all || Some(end.operation_id.as_str()) == settled);
		self.early_ends = kept;
		for end in released {
			let _ = self.replay.unbounded_send(Replay::Event(end.event));
		}
	}

	fn route(&mut self, event: OperationEvent, arrival: Arrival) -> Routed {
		let ends_operation = ends_operation(&event.kind);
		if self.stopped.contains_key(&event.operation_id) {
			if ends_storage_operation(&event.kind) {
				self.stopped.remove(&event.operation_id);
			}
			let next_parts = if ends_operation { self.retry_waiting() } else { Vec::new() };
			return Routed { deliver: None, next_parts };
		}
		let reading = self
			.reads
			.iter()
			.find(|(_, read)| read.running_operation() == Some(event.operation_id.as_str()))
			.map(|(caller_operation, _)| caller_operation.clone());
		let mut routed = match reading {
			Some(caller_operation) => self.route_part(caller_operation, event),
			None if matches!(arrival, Arrival::FromNode) &&
				self.replies_pending > 0 &&
				ends_storage_operation(&event.kind) =>
			{
				self.early_ends
					.push(EarlyEnd { operation_id: event.operation_id, event: event.raw });
				Routed { deliver: None, next_parts: Vec::new() }
			},
			None => Routed { deliver: Some(event.raw), next_parts: Vec::new() },
		};
		if ends_operation {
			routed.next_parts.extend(self.retry_waiting());
		}
		routed
	}

	/// Route `event` of the node operation answering part of the read the
	/// caller holds as `caller_operation`.
	fn route_part(&mut self, caller_operation: String, event: OperationEvent) -> Routed {
		let ends_read = match event.kind.as_str() {
			STORAGE_DONE => {
				let next_part = self
					.reads
					.get_mut(&caller_operation)
					.and_then(|read| read.next_part(&caller_operation));
				if let Some(next_part) = next_part {
					return Routed { deliver: None, next_parts: vec![next_part] };
				}
				true
			},
			OPERATION_ERROR | OPERATION_INACCESSIBLE => true,
			_ => false,
		};
		if ends_read {
			self.reads.remove(&caller_operation);
		}
		Routed { deliver: Some(event.reported_as(&caller_operation)), next_parts: Vec::new() }
	}

	/// Start again every read that waits for a slot.
	#[must_use = "the reads are left starting until these parts are started"]
	fn retry_waiting(&mut self) -> Vec<NextPart> {
		self.reads
			.iter_mut()
			.filter_map(|(caller_operation, read)| {
				let Part::WaitingForSlot { rest } = &mut read.part else {
					return None;
				};
				let items = mem::take(rest);
				read.part = Part::Starting;
				Some(read.part_of(caller_operation, items))
			})
			.collect()
	}

	/// Settle the read `part` belongs to with the node's reply to starting it.
	fn part_started(
		&mut self,
		part: NextPart,
		reply: Result<Box<RawValue>, RpcError>,
	) -> PartOutcome {
		let NextPart { caller_operation, items, .. } = part;
		let Some(read) = self.reads.get_mut(&caller_operation) else {
			return match reply.as_deref().ok().and_then(method_response) {
				Some(MethodResponse::Started(started)) => {
					self.stopped.insert(started.operation_id.clone(), Stop::Sent);
					PartOutcome::Orphaned { node_operation: started.operation_id }
				},
				Some(MethodResponse::LimitReached) | None => PartOutcome::Settled,
			};
		};
		let error = match reply {
			Ok(reply) => match method_response(&reply) {
				Some(MethodResponse::Started(started)) => {
					read.part = Part::started(started, items);
					return PartOutcome::Settled;
				},
				Some(MethodResponse::LimitReached) => {
					read.part = Part::WaitingForSlot { rest: items };
					return PartOutcome::Settled;
				},
				None => format!("unexpected reply to {STORAGE}: {}", reply.get()),
			},
			Err(error) => error.to_string(),
		};
		self.reads.remove(&caller_operation);
		PartOutcome::Failed { caller_operation, error }
	}
}

impl Part {
	/// The part the node `started` for `items`, with the items it left out as
	/// the rest.
	fn started(started: MethodResponseStarted, mut items: Vec<Value>) -> Self {
		let discarded = started.discarded_items.unwrap_or_default();
		let rest = items.split_off(items.len().saturating_sub(discarded));
		Self::Running { operation_id: started.operation_id, rest }
	}
}

impl PartialRead {
	/// The node operation answering part of this read now, if any.
	fn running_operation(&self) -> Option<&str> {
		match &self.part {
			Part::Running { operation_id, .. } => Some(operation_id),
			Part::Starting | Part::WaitingForSlot { .. } => None,
		}
	}

	/// Take the items after the running part, for the node to start next, once
	/// that part is done. `None` when it was the last.
	#[must_use = "the read is left starting until this part is started"]
	fn next_part(&mut self, caller_operation: &str) -> Option<NextPart> {
		let Part::Running { rest, .. } = &mut self.part else {
			return None;
		};
		if rest.is_empty() {
			return None;
		}
		let items = mem::take(rest);
		self.part = Part::Starting;
		Some(self.part_of(caller_operation, items))
	}

	fn part_of(&self, caller_operation: &str, items: Vec<Value>) -> NextPart {
		NextPart {
			caller_operation: caller_operation.to_string(),
			block_hash: self.block_hash.clone(),
			child_trie: self.child_trie.clone(),
			items,
		}
	}
}

impl OperationEvent {
	/// `event` read as an event of an operation, or handed back when it is
	/// none.
	fn parse(event: Box<RawValue>) -> Result<Self, Box<RawValue>> {
		let Ok(fields) = serde_json::from_str::<Map<String, Value>>(event.get()) else {
			return Err(event);
		};
		let text = |name: &str| fields.get(name).and_then(Value::as_str).map(str::to_string);
		let (Some(kind), Some(operation_id)) = (text("event"), text("operationId")) else {
			return Err(event);
		};
		Ok(Self { raw: event, fields, kind, operation_id })
	}

	/// This event reported under `operation_id`.
	fn reported_as(mut self, operation_id: &str) -> Box<RawValue> {
		if self.operation_id == operation_id {
			return self.raw;
		}
		self.fields.insert("operationId".to_string(), json!(operation_id));
		raw(&Value::Object(self.fields))
	}
}

impl RpcClientT for StorageReadClient {
	fn request_raw<'a>(
		&'a self,
		method: &'a str,
		params: Option<Box<RawValue>>,
	) -> RawRpcFuture<'a, Box<RawValue>> {
		Box::pin(async move {
			match method {
				STORAGE => self.storage(params).await,
				CONTINUE => self.continue_operation(params).await,
				STOP_OPERATION => self.stop_operation(params).await,
				_ => self.node.request_raw(method, params).await,
			}
		})
	}

	fn subscribe_raw<'a>(
		&'a self,
		sub: &'a str,
		params: Option<Box<RawValue>>,
		unsub: &'a str,
	) -> RawRpcFuture<'a, RawRpcSubscription> {
		Box::pin(async move {
			if sub == FOLLOW {
				self.follow(sub, params, unsub).await
			} else {
				self.node.subscribe_raw(sub, params, unsub).await
			}
		})
	}
}

/// The events of one follow, with every part of a partial read reported under
/// the operation id the caller holds. Owns the starts of those parts, so they
/// end with the follow.
struct FollowEvents {
	node: EventStream,
	replayed: mpsc::UnboundedReceiver<Replay>,
	/// Starts of the next part of partial reads. Each settles its read when
	/// the node replies, and yields the event that ends the read if the node
	/// failed to start the part.
	starts: FuturesUnordered<BoxFuture<'static, Option<Box<RawValue>>>>,
	/// Events ending the reads whose next part the node failed to start, not
	/// yet passed on.
	failed: VecDeque<Box<RawValue>>,
	client: StorageReadClient,
	subscription: String,
}

impl FollowEvents {
	/// Route one event, starting the parts it calls for, and return it unless
	/// it is held back or ends a part the caller does not see.
	fn route(&mut self, event: Box<RawValue>, arrival: Arrival) -> Option<Box<RawValue>> {
		let routed = {
			let mut follows = self.client.follows();
			let Some(state) = follows.get_mut(&self.subscription) else {
				return Some(event);
			};
			if state.is_idle() {
				return Some(event);
			}
			match OperationEvent::parse(event) {
				Ok(event) => state.route(event, arrival),
				Err(event) => return Some(event),
			}
		};
		self.start(routed.next_parts);
		routed.deliver
	}

	/// Poll the starts of parts until none is ready, so every reply that has
	/// arrived is settled.
	fn settle_starts(&mut self, cx: &mut Context<'_>) {
		use futures::StreamExt;

		while let Poll::Ready(Some(read_failed)) = self.starts.poll_next_unpin(cx) {
			self.failed.extend(read_failed);
		}
	}

	/// Ask the node to start `parts`, each settling its read when the node
	/// replies.
	fn start(&mut self, parts: Vec<NextPart>) {
		use futures::FutureExt;

		for part in parts {
			let client = self.client.clone();
			let follow = self.subscription.clone();
			self.starts
				.push(async move { client.start_next_part(&follow, part).await }.boxed());
		}
	}
}

impl Stream for FollowEvents {
	type Item = Result<Box<RawValue>, RpcError>;

	fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
		use futures::StreamExt;

		let this = self.get_mut();
		loop {
			this.settle_starts(cx);
			if let Some(read_failed) = this.failed.pop_front() {
				return Poll::Ready(Some(Ok(read_failed)));
			}
			let (event, arrival) = match this.replayed.poll_next_unpin(cx) {
				Poll::Ready(Some(Replay::Event(event))) => (event, Arrival::Replayed),
				Poll::Ready(Some(Replay::SlotFreed)) => {
					let retried = this
						.client
						.with_follow(&this.subscription, Follow::retry_waiting)
						.unwrap_or_default();
					this.start(retried);
					continue;
				},
				Poll::Ready(None) | Poll::Pending => {
					let answered = this
						.client
						.with_follow(&this.subscription, |state| state.answered_stops())
						.unwrap_or_default();
					match this.node.as_mut().poll_next(cx) {
						Poll::Ready(Some(Ok(event))) => (event, Arrival::FromNode),
						Poll::Pending => {
							// The node sent every event of an answered stop
							// before the answer, and none is left to take.
							if !answered.is_empty() {
								this.client.with_follow(&this.subscription, |state| {
									state.forget_stops(&answered)
								});
							}
							return Poll::Pending;
						},
						other => return other,
					}
				},
			};
			// The node's reply to a part reaches the client before the first
			// event of that part, but on another thread it can arrive while
			// the event is taken. Settled first, it lets every event find the
			// read it belongs to.
			this.settle_starts(cx);
			let starts_before = this.starts.len();
			if let Some(event) = this.route(event, arrival) {
				if this.starts.len() > starts_before || !this.failed.is_empty() {
					// The parts this event started have sent no request yet,
					// and failed reads wait to be passed on.
					cx.waker().wake_by_ref();
				}
				return Poll::Ready(Some(Ok(event)));
			}
		}
	}
}

impl Drop for FollowEvents {
	fn drop(&mut self) {
		self.client.follows().remove(&self.subscription);
	}
}

/// `reply` read as the node's answer to a chainHead method, if it is one.
fn method_response(reply: &RawValue) -> Option<MethodResponse> {
	serde_json::from_str(reply.get()).ok()
}

/// Whether a follow event of this kind ends a storage operation.
fn ends_storage_operation(kind: &str) -> bool {
	matches!(kind, STORAGE_DONE | OPERATION_ERROR | OPERATION_INACCESSIBLE)
}

/// Whether a follow event of this kind ends an operation, freeing its slots.
fn ends_operation(kind: &str) -> bool {
	ends_storage_operation(kind) || matches!(kind, "operationBodyDone" | "operationCallDone")
}

fn raw(value: &Value) -> Box<RawValue> {
	serde_json::value::to_raw_value(value).expect("a JSON value serializes as JSON")
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
