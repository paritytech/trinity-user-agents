use core::future::Future;
use std::{
	collections::{HashMap, HashSet},
	sync::{
		Arc, Mutex,
		mpsc::{Receiver, TryRecvError},
	},
	thread,
};

use futures::{
	executor::block_on,
	future::{AbortHandle, abortable, join_all},
};
use parity_scale_codec::Encode;
use serde_json::{Value, json};
use sp_crypto_hashing::blake2_256;
use subxt::config::substrate::{Digest, SubstrateHeader};

use super::*;
use crate::{
	chain_runtime::RuntimeFailureKind,
	host_internal::extrinsic::tests::bulletin_runtime_call,
	platform::JsonRpcConnection,
	test_support::{
		ANSWER_WAIT, ScriptedProvider, finish, later_notification_sender, next,
		notification_sender, sent_count, wait_until,
	},
	time::ManualTimer,
};

const GENESIS: H256 = H256([0xaa; 32]);

/// How long a test waits before it takes a request for never sent.
const SETTLE: Duration = Duration::from_millis(50);

/// The pause before the first reopen.
const REOPEN_PAUSE: Duration = Duration::from_secs(1);

/// A chainHead node whose follows, operations and answers a test scripts.
struct Node {
	/// The canonical chain, by block number.
	headers: Vec<SubstrateHeader<H256>>,
	/// The blocks the next follow reports finalized in `initialized`.
	initialized: Vec<u64>,
	/// Follows accepted so far. The newest is `follow-<count>`.
	follows: usize,
	/// Whether a follow is answered with the error of a node out of follows.
	refuses_follows: bool,
	/// How many header reads are answered `null` before one is served.
	null_headers: usize,
	/// Whether an operation started is left running until a test ends it.
	holds_operations: bool,
	/// Whether an operation's events are sent while the reply that names it
	/// is held back until a test delivers it.
	holds_start_replies: bool,
	/// How many starts are answered `limitReached` before one is accepted.
	limit_reached: usize,
	/// How many starts are answered with the error of an unpinned block.
	unpinned: usize,
	/// The `discardedItems` of each storage start.
	discarded_items: usize,
	/// Whether an unpin is answered with an error.
	rejects_unpins: bool,
	/// Whether a `stopOperation` is left unanswered until a test answers it.
	holds_stops: bool,
	/// The values `chainHead_v1_storage` finds, by key.
	storage: HashMap<Vec<u8>, Vec<u8>>,
	/// The extrinsics `chainHead_v1_body` answers.
	body: Vec<Vec<u8>>,
	/// The extrinsics of the blocks whose body is not `body`.
	bodies: HashMap<H256, Vec<Vec<u8>>>,
	/// The `System.Events` value of each block that has one.
	events: HashMap<H256, Vec<u8>>,
	/// The blocks whose body read ends in an error.
	failing_bodies: HashSet<H256>,
	operations: usize,
	/// The slots of each operation started and neither ended nor stopped.
	running: HashMap<String, usize>,
	/// The most slots running at once.
	most_running: usize,
	/// The frames that end each held operation.
	held: Vec<(String, Vec<String>)>,
	/// The request id of each `stopOperation` left unanswered.
	held_stops: Vec<Value>,
	/// The start replies held back.
	held_start_replies: Vec<String>,
}

impl Default for Node {
	fn default() -> Self {
		let mut headers: Vec<SubstrateHeader<H256>> = Vec::new();
		for number in 0..=8 {
			let parent_hash = headers.last().map_or_default(header_hash);
			headers.push(header(number, parent_hash, 0));
		}
		Self {
			headers,
			initialized: vec![1],
			follows: 0,
			refuses_follows: false,
			null_headers: 0,
			holds_operations: false,
			holds_start_replies: false,
			limit_reached: 0,
			unpinned: 0,
			discarded_items: 0,
			rejects_unpins: false,
			holds_stops: false,
			storage: HashMap::new(),
			body: Vec::new(),
			bodies: HashMap::new(),
			events: HashMap::new(),
			failing_bodies: HashSet::new(),
			operations: 0,
			running: HashMap::new(),
			most_running: 0,
			held: Vec::new(),
			held_stops: Vec::new(),
			held_start_replies: Vec::new(),
		}
	}
}

fn header(number: u64, parent_hash: H256, fork: u8) -> SubstrateHeader<H256> {
	SubstrateHeader {
		parent_hash,
		number,
		state_root: H256([fork; 32]),
		extrinsics_root: H256::zero(),
		digest: Digest::default(),
	}
}

fn header_hash(header: &SubstrateHeader<H256>) -> H256 {
	H256(blake2_256(&header.encode()))
}

fn hex(bytes: &[u8]) -> String {
	format!("0x{}", hex::encode(bytes))
}

fn unhex(value: &Value) -> Vec<u8> {
	hex::decode(value.as_str().unwrap().trim_start_matches("0x")).unwrap()
}

fn follow_event(follow: &str, result: Value) -> String {
	json!({
		"jsonrpc": "2.0",
		"method": "chainHead_v1_followEvent",
		"params": {"subscription": follow, "result": result}
	})
	.to_string()
}

impl Node {
	/// A node whose canonical chain runs to block `best`.
	fn with_blocks(best: u64) -> Self {
		let mut node = Self::default();
		for number in node.headers.len() as u64..=best {
			let parent_hash = node.headers.last().map_or_default(header_hash);
			node.headers.push(header(number, parent_hash, 0));
		}
		node
	}

	fn block(&self, number: u64) -> HashAndNumber {
		HashAndNumber { hash: header_hash(&self.headers[number as usize]), number }
	}

	fn follow(&self) -> String {
		format!("follow-{}", self.follows)
	}

	fn respond(&mut self, request: &str) -> Vec<String> {
		let request: Value = serde_json::from_str(request).unwrap();
		let id = request["id"].clone();
		let params = &request["params"];
		let reply =
			|result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
		let refuse = |code: i32| {
			json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": "refused"}})
				.to_string()
		};
		match request["method"].as_str().unwrap() {
			"chainHead_v1_follow" if self.refuses_follows => vec![refuse(-32800)],
			"chainHead_v1_follow" => {
				self.follows += 1;
				let hashes: Vec<H256> =
					self.initialized.iter().map(|number| self.block(*number).hash).collect();
				let initialized = json!({
					"event": "initialized",
					"finalizedBlockHashes": hashes,
					"finalizedBlockRuntime": {"type": "valid", "spec": {
						"specName": "bulletin",
						"implName": "bulletin",
						"specVersion": 1,
						"implVersion": 1,
						"transactionVersion": 1,
						"apis": {}
					}}
				});
				vec![reply(json!(self.follow())), follow_event(&self.follow(), initialized)]
			},
			"chainHead_v1_header" if self.null_headers > 0 => {
				self.null_headers -= 1;
				vec![reply(Value::Null)]
			},
			"chainHead_v1_header" => {
				let hash = H256::from_slice(&unhex(&params[1]));
				let header = self.headers.iter().find(|header| header_hash(header) == hash);
				vec![reply(header.map_or(Value::Null, |header| json!(hex(&header.encode()))))]
			},
			"chainHead_v1_unpin" if self.rejects_unpins => vec![refuse(-32801)],
			"chainHead_v1_stopOperation" => {
				let stopped = params[1].as_str().unwrap();
				self.running.remove(stopped);
				self.held.retain(|(operation, _)| operation != stopped);
				if self.holds_stops {
					self.held_stops.push(request["id"].clone());
					return Vec::new();
				}
				vec![reply(Value::Null)]
			},
			// The runtime call client asks for the hash of the runtime code,
			// which this node does not serve.
			"chainHead_v1_storage"
				if params[2].as_array().unwrap().iter().any(|item| item["type"] != "value") =>
			{
				vec![reply(Value::Null)]
			},
			"chainHead_v1_storage" | "chainHead_v1_call" | "chainHead_v1_body" => {
				if self.unpinned > 0 {
					self.unpinned -= 1;
					return vec![refuse(-32801)];
				}
				if self.limit_reached > 0 {
					self.limit_reached -= 1;
					return vec![reply(json!({"result": "limitReached"}))];
				}
				self.start(&request, reply)
			},
			_ => vec![reply(Value::Null)],
		}
	}

	/// Starts the operation `request` asks for, and ends it unless the node
	/// holds its operations.
	fn start(&mut self, request: &Value, reply: impl Fn(Value) -> String) -> Vec<String> {
		let params = &request["params"];
		let follow = params[0].as_str().unwrap();
		let at = H256::from_slice(&unhex(&params[1]));
		self.operations += 1;
		let operation = format!("operation-{}", self.operations);
		let done = |event: Value| follow_event(follow, event);
		let mut started = json!({"result": "started", "operationId": operation});
		let (slots, end) = match request["method"].as_str().unwrap() {
			"chainHead_v1_storage" => {
				let keys: Vec<Vec<u8>> =
					params[2].as_array().unwrap().iter().map(|item| unhex(&item["key"])).collect();
				started["discardedItems"] = json!(self.discarded_items);
				let value = |key: &Vec<u8>| match *key == system_events_key() {
					true => self.events.get(&at),
					false => self.storage.get(key),
				};
				let items: Vec<Value> = keys
					.iter()
					.filter_map(|key| Some((key, value(key)?)))
					.map(|(key, value)| json!({"key": hex(key), "value": hex(value)}))
					.collect();
				let found = json!({
					"event": "operationStorageItems", "operationId": operation, "items": items
				});
				let ended = json!({"event": "operationStorageDone", "operationId": operation});
				(keys.len(), vec![done(found), done(ended)])
			},
			"chainHead_v1_call" => {
				let function = params[2].as_str().unwrap();
				let output =
					bulletin_runtime_call(function).unwrap_or_else(|| function.as_bytes().to_vec());
				let ended = json!({
					"event": "operationCallDone", "operationId": operation, "output": hex(&output)
				});
				(1, vec![done(ended)])
			},
			_ if self.failing_bodies.contains(&at) => {
				let ended = json!({
					"event": "operationError", "operationId": operation, "error": "no body"
				});
				(1, vec![done(ended)])
			},
			_ => {
				let body = self.bodies.get(&at).unwrap_or(&self.body);
				let extrinsics: Vec<String> = body.iter().map(|bytes| hex(bytes)).collect();
				let ended = json!({
					"event": "operationBodyDone", "operationId": operation, "value": extrinsics
				});
				(1, vec![done(ended)])
			},
		};
		if self.holds_start_replies {
			self.held_start_replies.push(reply(started));
			return end;
		}
		let mut frames = vec![reply(started)];
		if self.holds_operations {
			self.running.insert(operation.clone(), slots);
			self.most_running = self.most_running.max(self.running.values().sum());
			self.held.push((operation, end));
		} else {
			frames.extend(end);
		}
		frames
	}
}

/// A scripted node, the runtime over it and the runtime's clock.
struct Served {
	node: Arc<Mutex<Node>>,
	provider: Arc<ScriptedProvider>,
	chain: ChainRuntime,
	timer: Arc<ManualTimer>,
}

fn serve(node: Node) -> Served {
	let node = Arc::new(Mutex::new(node));
	let responder = node.clone();
	let provider = Arc::new(ScriptedProvider::with_frames(move |request| {
		responder.lock().unwrap().respond(request)
	}));
	let timer = Arc::new(ManualTimer::default());
	let chain = ChainRuntime::new(provider.clone(), Spawner::for_test()).with_timer(timer.clone());
	Served { node, provider, chain, timer }
}

impl Served {
	fn hub(&self) -> FollowHub {
		self.chain.follow_hub(GENESIS).expect("the core scope has a hub")
	}

	fn script(&self, change: impl FnOnce(&mut Node)) {
		change(&mut self.node.lock().unwrap());
	}

	fn block(&self, number: u64) -> HashAndNumber {
		self.node.lock().unwrap().block(number)
	}

	fn follows(&self) -> usize {
		self.node.lock().unwrap().follows
	}

	/// Every request for `method` the core sent, in order.
	fn sent(&self, method: &str) -> Vec<Value> {
		let sent = self.provider.sent.lock().unwrap();
		sent.iter()
			.map(|request| serde_json::from_str::<Value>(request).unwrap())
			.filter(|request| request["method"] == method)
			.collect()
	}

	/// The function of every runtime call the core sent, in order.
	fn calls(&self) -> Vec<String> {
		self.sent("chainHead_v1_call")
			.iter()
			.map(|request| request["params"][2].as_str().unwrap().to_string())
			.collect()
	}

	/// The hashes of every unpin the core sent, in order.
	fn unpins(&self) -> Vec<Vec<H256>> {
		self.sent("chainHead_v1_unpin")
			.iter()
			.map(|request| serde_json::from_value(request["params"][1].clone()).unwrap())
			.collect()
	}

	/// Delivers `frames` on the newest connection.
	fn deliver(&self, frames: Vec<String>) {
		let later = self.provider.connect_calls.load(Ordering::SeqCst).saturating_sub(1);
		let sender = match later {
			0 => notification_sender(&self.provider),
			later => later_notification_sender(&self.provider, later - 1).expect("the connection"),
		};
		for frame in frames {
			sender.unbounded_send(frame).unwrap();
		}
	}

	/// Sends `event` on the newest follow.
	fn event(&self, event: Value) {
		let follow = self.node.lock().unwrap().follow();
		self.deliver(vec![follow_event(&follow, event)]);
	}

	fn new_block(&self, number: u64) {
		self.new_block_on(self.block(number).hash, self.block(number - 1).hash);
	}

	fn new_block_on(&self, hash: H256, parent: H256) {
		self.event(json!({
			"event": "newBlock", "blockHash": hash, "parentBlockHash": parent, "newRuntime": null
		}));
	}

	fn best(&self, number: u64) {
		let best = self.block(number).hash;
		self.event(json!({"event": "bestBlockChanged", "bestBlockHash": best}));
	}

	fn finalized(&self, numbers: &[u64], pruned: &[H256]) {
		let finalized: Vec<H256> = numbers.iter().map(|number| self.block(*number).hash).collect();
		self.event(json!({
			"event": "finalized", "finalizedBlockHashes": finalized, "prunedBlockHashes": pruned
		}));
	}

	fn stop(&self) {
		self.event(json!({"event": "stop"}));
	}

	/// Closes the first connection under the hub, with no `stop`.
	fn close_connection(&self) {
		self.provider.sender.lock().unwrap().take();
	}

	/// Ends the oldest operation the node holds.
	fn end_operation(&self) {
		let (operation, end) = self.node.lock().unwrap().held.remove(0);
		self.node.lock().unwrap().running.remove(&operation);
		self.deliver(end);
	}

	/// Delivers every start reply the node holds.
	fn deliver_start_replies(&self) {
		let replies = core::mem::take(&mut self.node.lock().unwrap().held_start_replies);
		self.deliver(replies);
	}

	/// Answers every `stopOperation` the node holds.
	fn answer_stops(&self) {
		let stops = core::mem::take(&mut self.node.lock().unwrap().held_stops);
		let answers = stops
			.into_iter()
			.map(|id| json!({"jsonrpc": "2.0", "id": id, "result": null}).to_string())
			.collect();
		self.deliver(answers);
	}

	/// The block each request for `method` the core sent reads, in order.
	fn read_at(&self, method: &str) -> Vec<H256> {
		self.sent(method)
			.iter()
			.map(|request| H256::from_slice(&unhex(&request["params"][1])))
			.collect()
	}

	/// How many times the core read the body and the events of block
	/// `number`.
	fn scans_of(&self, number: u64) -> (usize, usize) {
		let hash = self.block(number).hash;
		let reads = |method: &str| self.read_at(method).iter().filter(|at| **at == hash).count();
		(reads("chainHead_v1_body"), reads("chainHead_v1_storage"))
	}

	/// Waits until the core has asked for both reads of the scan of block
	/// `number`.
	fn wait_for_scan(&self, number: u64) {
		wait_until(|| self.scans_of(number) == (1, 1), "the hub scans the block");
	}

	/// What the hub scanned of block `number`, once the hub has ended any
	/// scan of it in flight.
	fn scanned(&self, hub: &FollowHub, number: u64) -> Option<Arc<ScannedBlock>> {
		finish(ANSWER_WAIT, hub.scanned(self.block(number).hash)).expect("the hub answers")
	}

	/// Reports blocks `from..=to` one at a time, each finalized as it is
	/// reported.
	fn finalize_each(&self, from: u64, to: u64) {
		for number in from..=to {
			self.new_block(number);
			self.finalized(&[number], &[]);
		}
	}

	/// Waits for the pause before a reopen, then lets it pass.
	fn pass_reopen_pause(&self) {
		wait_until(
			|| self.timer.remaining().contains(&REOPEN_PAUSE),
			"the hub pauses before it reopens",
		);
		self.timer.advance(REOPEN_PAUSE);
	}

	/// Waits until the hub has taken every command and event sent so far that
	/// moves its finalized block to `number`.
	fn wait_for_finalized(&self, hub: &FollowHub, number: u64) {
		wait_until(
			|| block_on(hub.current()).is_ok_and(|heads| heads.finalized.number == number),
			"the hub reports the finalized block",
		);
	}
}

/// A future running on its own thread, so the test can script the node and
/// the clock under it.
struct Running<T> {
	output: Receiver<Option<T>>,
	abort: AbortHandle,
}

fn start<T: Send + 'static>(future: impl Future<Output = T> + Send + 'static) -> Running<T> {
	let (future, abort) = abortable(future);
	let (sender, output) = std::sync::mpsc::channel();
	thread::spawn(move || {
		let _ = sender.send(block_on(future).ok());
	});
	Running { output, abort }
}

impl<T> Running<T> {
	fn finish(self) -> T {
		let output = self.output.recv_timeout(ANSWER_WAIT).expect("the future finishes");
		output.expect("the future was not dropped")
	}

	/// Whether the future has neither finished nor been dropped.
	fn is_running(&self) -> bool {
		matches!(self.output.try_recv(), Err(TryRecvError::Empty))
	}

	/// Drops the future where it is.
	fn drop_now(self) {
		self.abort.abort();
		let output = self.output.recv_timeout(ANSWER_WAIT).expect("the future is dropped");
		assert!(output.is_none(), "the future finished before it was dropped");
	}
}

type Read<T> = Result<T, RunError<HubError>>;

/// One run making every one of `functions` as a runtime call at once.
fn run_calls(hub: &FollowHub, at: At, functions: &[&str]) -> Running<Read<Vec<Vec<u8>>>> {
	let hub = hub.clone();
	let functions: Vec<String> = functions.iter().map(ToString::to_string).collect();
	start(async move {
		hub.run(at, |lease| {
			let functions = functions.clone();
			async move {
				let calls = functions.iter().map(|function| lease.call(function, &[]));
				join_all(calls).await.into_iter().collect()
			}
		})
		.await
	})
}

fn run_call(hub: &FollowHub, at: At, function: &str) -> Running<Read<Vec<Vec<u8>>>> {
	run_calls(hub, at, &[function])
}

/// The block a lease at `at` pins.
fn leased(hub: &FollowHub, at: At) -> Read<HashAndNumber> {
	finish(ANSWER_WAIT, hub.run(at, |lease| async move { Ok(lease.block()) }))
}

fn named(index: usize) -> String {
	format!("call_{index}")
}

/// Whatever the burst, the hub opens one follow, and the
/// client that submits transactions opens the only other.
#[test]
fn a_burst_of_reads_of_every_kind_opens_one_follow() {
	let key = b"key".to_vec();
	let served = serve(Node {
		storage: HashMap::from([(key.clone(), b"value".to_vec())]),
		body: vec![b"extrinsic".to_vec()],
		..Node::default()
	});
	let hub = served.hub();

	let reads: Vec<Running<Read<()>>> = (0..50)
		.map(|index| {
			let (hub, key) = (hub.clone(), key.clone());
			start(async move {
				hub.run(At::Best, |lease| {
					let key = key.clone();
					async move {
						match index % 4 {
							0 => assert_eq!(lease.call("echo", &[]).await?, b"echo"),
							1 => assert_eq!(lease.body().await?, vec![b"extrinsic".to_vec()]),
							2 => {
								let values = lease.storage(vec![key, b"absent".to_vec()]).await?;
								assert_eq!(values, vec![Some(b"value".to_vec()), None]);
							},
							_ => {
								assert!(lease.metadata().await?.pallet_by_name("System").is_some())
							},
						}
						Ok(())
					}
				})
				.await
			})
		})
		.collect();
	for read in reads {
		assert_eq!(read.finish(), Ok(()));
	}

	assert_eq!(served.follows(), 1);
	// Every reader of the metadata shared one download.
	let downloads = served
		.calls()
		.iter()
		.filter(|function| *function == "Metadata_metadata_at_version")
		.count();
	assert_eq!(downloads, 1);

	finish(ANSWER_WAIT, served.chain.current_block(GENESIS.as_bytes()))
		.expect("the client that submits reads the current block");
	assert_eq!(sent_count(&served.provider, "chainHead_v1_follow"), 2);
}

/// The hub never runs more than its 12 slots.
#[test]
fn no_more_than_twelve_operations_run_at_once() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let functions: Vec<String> = (0..20).map(named).collect();
	let functions: Vec<&str> = functions.iter().map(String::as_str).collect();
	let run = run_calls(&hub, At::Best, &functions);

	for started in 12..=20 {
		wait_until(|| served.calls().len() == started, "the next operation starts");
		thread::sleep(SETTLE);
		assert_eq!(served.calls().len(), started, "an operation started with no slot free");
		served.end_operation();
	}
	for _ in 0..11 {
		served.end_operation();
	}

	assert_eq!(run.finish().map(|outputs| outputs.len()), Ok(20));
	assert_eq!(served.node.lock().unwrap().most_running, 12);
}

/// Each key of a storage read takes a slot.
#[test]
fn each_storage_key_takes_a_slot() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let reader = hub.clone();
	let run: Running<Read<()>> = start(async move {
		reader
			.run(At::Best, |lease| async move {
				let keys = |prefix: u8| (0..6).map(|key| vec![prefix, key]).collect::<Vec<_>>();
				let (first, second, call) = futures::join!(
					lease.storage(keys(1)),
					lease.storage(keys(2)),
					lease.call("call", &[])
				);
				assert_eq!(first?, vec![None; 6]);
				assert_eq!(second?, vec![None; 6]);
				call.map(drop)
			})
			.await
	});

	wait_until(|| served.sent("chainHead_v1_storage").len() == 2, "both storage reads start");
	thread::sleep(SETTLE);
	assert_eq!(served.calls(), Vec::<String>::new(), "the call started with no slot free");

	served.end_operation();
	wait_until(|| served.calls().len() == 1, "the call starts once six slots are free");
	served.end_operation();
	served.end_operation();
	assert_eq!(run.finish(), Ok(()));
	assert_eq!(served.node.lock().unwrap().most_running, 12);
}

/// A read whose lease dropped keeps its slot until the node
/// has answered its `stopOperation`.
#[test]
fn a_dropped_read_frees_its_slot_once_the_node_answers_its_stop() {
	let served = serve(Node { holds_operations: true, holds_stops: true, ..Node::default() });
	let hub = served.hub();
	let functions: Vec<String> = (0..12).map(named).collect();
	let functions: Vec<&str> = functions.iter().map(String::as_str).collect();
	let dropped = run_calls(&hub, At::Best, &functions);
	wait_until(|| served.calls().len() == 12, "the hub's slots fill");
	let waiting = run_call(&hub, At::Best, "waiting");

	dropped.drop_now();
	wait_until(
		|| served.sent("chainHead_v1_stopOperation").len() == 12,
		"the hub stops each operation of the dropped lease",
	);
	thread::sleep(SETTLE);
	assert_eq!(served.calls().len(), 12, "a slot was reused before the node let go of it");

	served.answer_stops();
	wait_until(|| served.calls().len() == 13, "the waiting read starts");
	assert_eq!(served.calls()[12], "waiting");
	served.end_operation();
	assert_eq!(waiting.finish(), Ok(vec![b"waiting".to_vec()]));
}

/// A run past its deadline while its operations run is
/// stopped the same way.
#[test]
fn a_read_past_its_deadline_frees_its_slot_once_the_node_answers_its_stop() {
	let served = serve(Node { holds_operations: true, holds_stops: true, ..Node::default() });
	let hub = served.hub();
	let functions: Vec<String> = (0..12).map(named).collect();
	let functions: Vec<&str> = functions.iter().map(String::as_str).collect();
	let late = run_calls(&hub, At::Best, &functions);
	wait_until(|| served.calls().len() == 12, "the hub's slots fill");
	served.timer.advance(Duration::from_secs(10));
	let waiting = run_call(&hub, At::Best, "waiting");
	wait_until(|| served.timer.remaining().len() == 2, "the second run starts its deadline");

	served.timer.advance(Duration::from_secs(20));
	assert_eq!(late.finish(), Err(RunError::Hub(HubError::Deadline)));
	wait_until(
		|| served.sent("chainHead_v1_stopOperation").len() == 12,
		"the hub stops each operation of the late run",
	);
	thread::sleep(SETTLE);
	assert_eq!(served.calls().len(), 12, "a slot was reused before the node let go of it");

	served.answer_stops();
	wait_until(|| served.calls().len() == 13, "the waiting read starts");
	served.end_operation();
	assert_eq!(waiting.finish(), Ok(vec![b"waiting".to_vec()]));
}

/// A queued read whose caller left is never sent.
#[test]
fn a_queued_read_whose_caller_left_is_never_sent() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let functions: Vec<String> = (0..12).map(named).collect();
	let functions: Vec<&str> = functions.iter().map(String::as_str).collect();
	let running = run_calls(&hub, At::Best, &functions);
	wait_until(|| served.calls().len() == 12, "the hub's slots fill");

	let left = run_call(&hub, At::Best, "left");
	thread::sleep(SETTLE);
	left.drop_now();
	let stays = run_call(&hub, At::Best, "stays");
	thread::sleep(SETTLE);
	served.end_operation();

	wait_until(|| served.calls().len() == 13, "the read still waited for starts");
	assert_eq!(served.calls()[12], "stays");
	for _ in 0..12 {
		served.end_operation();
	}
	assert_eq!(stays.finish(), Ok(vec![b"stays".to_vec()]));
	assert_eq!(running.finish().map(|outputs| outputs.len()), Ok(12));
	assert!(!served.calls().contains(&"left".to_string()));
	assert_eq!(served.sent("chainHead_v1_stopOperation").len(), 0);
}

/// The node may send an operation's events before the reply that names it.
#[test]
fn events_that_arrive_before_the_start_reply_are_held_for_it() {
	let key = b"key".to_vec();
	let served = serve(Node {
		holds_start_replies: true,
		storage: HashMap::from([(key.clone(), b"value".to_vec())]),
		..Node::default()
	});
	let hub = served.hub();
	let reader = hub.clone();
	let run: Running<Read<()>> = start(async move {
		reader
			.run(At::Best, |lease| {
				let key = key.clone();
				async move {
					let (call, values) =
						futures::join!(lease.call("call", &[]), lease.storage(vec![key]));
					assert_eq!(call?, b"call");
					assert_eq!(values?, vec![Some(b"value".to_vec())]);
					Ok(())
				}
			})
			.await
	});
	wait_until(
		|| served.node.lock().unwrap().held_start_replies.len() == 2,
		"both operations are asked for",
	);
	thread::sleep(SETTLE);

	served.deliver_start_replies();

	assert_eq!(run.finish(), Ok(()));
}

/// A paused operation goes on once the hub asks the node to continue it.
#[test]
fn an_operation_waiting_to_continue_is_continued() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let run = run_call(&hub, At::Best, "read");
	wait_until(|| served.calls().len() == 1, "the operation starts");

	served.event(json!({"event": "operationWaitingForContinue", "operationId": "operation-1"}));

	wait_until(|| served.sent("chainHead_v1_continue").len() == 1, "the hub continues it");
	assert_eq!(
		served.sent("chainHead_v1_continue")[0]["params"],
		json!(["follow-1", "operation-1"])
	);
	served.end_operation();
	assert_eq!(run.finish(), Ok(vec![b"read".to_vec()]));
}

/// An operation under a follow that ends by `end` runs once more on the next
/// follow.
fn reruns_after(end: impl FnOnce(&Served)) {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let run = run_call(&hub, At::Best, "read");
	wait_until(|| served.calls().len() == 1, "the operation starts");

	end(&served);
	served.pass_reopen_pause();

	wait_until(|| served.calls().len() == 2, "the operation runs again on the new follow");
	assert_eq!(served.follows(), 2);
	assert_eq!(served.sent("chainHead_v1_call")[1]["params"][0], "follow-2");
	served.script(|node| drop(node.held.remove(0)));
	served.end_operation();
	assert_eq!(run.finish(), Ok(vec![b"read".to_vec()]));
}

#[test]
fn an_operation_reruns_after_a_stop_event() {
	reruns_after(Served::stop);
}

#[test]
fn an_operation_reruns_after_its_connection_closes_with_no_stop() {
	reruns_after(Served::close_connection);
}

#[test]
fn an_operation_reruns_after_a_stream_error() {
	reruns_after(|served| served.event(json!({"event": "noSuchEvent"})));
}

#[test]
fn a_second_stop_ends_the_run_as_stopped() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let run = run_call(&hub, At::Best, "read");
	wait_until(|| served.calls().len() == 1, "the operation starts");
	served.stop();
	served.pass_reopen_pause();
	wait_until(|| served.calls().len() == 2, "the operation runs again on the new follow");

	served.stop();

	assert_eq!(run.finish(), Err(RunError::Hub(HubError::Stopped)));
}

/// The node is out of slots for now, so the operation waits for one of the
/// hub's own to end.
#[test]
fn a_refused_start_is_sent_again_when_one_of_the_hubs_operations_ends() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let first = run_call(&hub, At::Best, "first");
	wait_until(|| served.calls().len() == 1, "the first operation starts");
	served.script(|node| node.limit_reached = 1);
	let refused = run_call(&hub, At::Best, "refused");
	wait_until(|| served.calls().len() == 2, "the second operation is refused");
	thread::sleep(SETTLE);
	assert_eq!(served.calls().len(), 2, "the refused operation did not wait");

	served.end_operation();

	assert_eq!(first.finish(), Ok(vec![b"first".to_vec()]));
	wait_until(|| served.calls().len() == 3, "the refused operation is sent again");
	served.end_operation();
	assert_eq!(refused.finish(), Ok(vec![b"refused".to_vec()]));
	assert_eq!(served.follows(), 1);
}

/// With nothing of the hub's running, a refusal means the node no longer
/// knows the follow.
#[test]
fn a_refused_start_with_nothing_running_ends_the_follow() {
	let served = serve(Node { limit_reached: 1, ..Node::default() });
	let hub = served.hub();
	let run = run_call(&hub, At::Best, "read");

	served.pass_reopen_pause();

	assert_eq!(run.finish(), Ok(vec![b"read".to_vec()]));
	assert_eq!(served.follows(), 2);
}

#[test]
fn discarded_storage_items_fail_the_read() {
	let served = serve(Node { discarded_items: 1, ..Node::default() });
	let hub = served.hub();

	let read = finish(
		ANSWER_WAIT,
		hub.run(At::Best, |lease| async move { lease.storage(vec![vec![1], vec![2]]).await }),
	);

	std::assert_matches!(read, Err(RunError::Op(HubError::Failed(_))));
	wait_until(
		|| served.sent("chainHead_v1_stopOperation").len() == 1,
		"the hub stops the operation the node cut short",
	);
	assert_eq!(served.follows(), 1);
}

#[test]
fn a_block_the_node_no_longer_pins_fails_only_its_operation() {
	let served = serve(Node { unpinned: 1, ..Node::default() });
	let hub = served.hub();

	let reads = finish(
		ANSWER_WAIT,
		hub.run(At::Best, |lease| async move {
			let refused = lease.call("refused", &[]).await;
			let served = lease.call("served", &[]).await;
			Ok::<_, HubError>((refused, served))
		}),
	);

	assert_eq!(reads, Ok((Err(HubError::UnknownBlock), Ok(b"served".to_vec()))));
	assert_eq!(served.follows(), 1);
}

#[test]
fn a_rejected_unpin_ends_the_follow() {
	let served = serve(Node { initialized: vec![1, 2], rejects_unpins: true, ..Node::default() });
	let hub = served.hub();
	let _heads = hub.heads(WatchedHead::Best);

	wait_until(|| served.unpins().len() == 1, "the hub unpins the older block");
	served.script(|node| node.rejects_unpins = false);
	served.pass_reopen_pause();

	wait_until(|| served.follows() == 2, "the hub opens a new follow");
	assert_eq!(leased(&hub, At::Finalized), Ok(served.block(2)));
}

#[test]
fn a_finalized_block_below_the_new_follow_is_unknown_at_once() {
	let served = serve(Node::default());
	let hub = served.hub();
	served.wait_for_finalized(&hub, 1);
	let finalized_before = served.block(1);
	assert_eq!(leased(&hub, At::Block(finalized_before)), Ok(served.block(1)));

	served.script(|node| node.initialized = vec![3]);
	served.stop();
	served.pass_reopen_pause();
	served.wait_for_finalized(&hub, 3);

	assert_eq!(
		leased(&hub, At::Block(finalized_before)),
		Err(RunError::Hub(HubError::UnknownBlock))
	);
}

/// A lease waiting on a block the follow has not reported ends as soon as
/// the follow finalizes its height with another block.
#[test]
fn a_waiting_block_is_unknown_once_its_height_is_finalized() {
	let served = serve(Node::default());
	let hub = served.hub();
	served.wait_for_finalized(&hub, 1);
	let other = HashAndNumber { hash: H256([9; 32]), number: 2 };
	let waiting = start(async move { hub.run(At::Block(other), |_| async { Ok(()) }).await });
	wait_until(|| served.timer.remaining() == vec![DEADLINE], "the run starts its deadline");
	assert!(waiting.is_running());

	served.new_block(2);
	served.finalized(&[2], &[]);

	let outcome: Read<()> = waiting.finish();
	assert_eq!(outcome, Err(RunError::Hub(HubError::UnknownBlock)));
}

#[test]
fn the_deadline_ends_a_run_that_waits_on_a_slot() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let functions: Vec<String> = (0..12).map(named).collect();
	let functions: Vec<&str> = functions.iter().map(String::as_str).collect();
	let _running = run_calls(&hub, At::Best, &functions);
	wait_until(|| served.calls().len() == 12, "the hub's slots fill");
	let waiting = run_call(&hub, At::Best, "waiting");
	wait_until(|| served.timer.remaining().len() == 2, "the second run starts its deadline");

	served.timer.advance(DEADLINE);

	assert_eq!(waiting.finish(), Err(RunError::Hub(HubError::Deadline)));
	assert_eq!(served.calls().len(), 12);
}

#[test]
fn the_deadline_ends_a_run_that_waits_on_a_lease() {
	let served = serve(Node::default());
	let hub = served.hub();
	let unreported = HashAndNumber { hash: H256([9; 32]), number: 9 };
	let waiting = start(async move { hub.run(At::Block(unreported), |_| async { Ok(()) }).await });
	wait_until(|| served.timer.remaining() == vec![DEADLINE], "the run starts its deadline");
	wait_until(|| served.sent("chainHead_v1_header").len() == 1, "the follow reports its heads");

	served.timer.advance(DEADLINE);

	let outcome: Read<()> = waiting.finish();
	assert_eq!(outcome, Err(RunError::Hub(HubError::Deadline)));
}

#[test]
fn the_deadline_ends_a_run_that_waits_on_an_attempt() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let run = run_call(&hub, At::Best, "read");
	wait_until(|| served.calls().len() == 1, "the operation starts");

	served.timer.advance(DEADLINE);

	assert_eq!(run.finish(), Err(RunError::Hub(HubError::Deadline)));
	wait_until(
		|| served.sent("chainHead_v1_stopOperation").len() == 1,
		"the hub stops the operation of the late run",
	);
}

#[test]
fn every_initialized_hash_but_the_newest_is_unpinned_at_once() {
	let served = serve(Node { initialized: vec![1, 2, 3], ..Node::default() });
	let hub = served.hub();

	served.wait_for_finalized(&hub, 3);

	assert_eq!(served.unpins(), vec![vec![served.block(1).hash, served.block(2).hash]]);
}

#[test]
fn a_block_is_unpinned_ten_seconds_after_it_is_finalized_past_or_pruned() {
	let served = serve(Node::default());
	let hub = served.hub();
	served.wait_for_finalized(&hub, 1);
	let fork = header_hash(&header(2, served.block(1).hash, 1));

	served.new_block(2);
	served.new_block_on(fork, served.block(1).hash);
	served.finalized(&[2], &[fork]);
	served.wait_for_finalized(&hub, 2);
	served.timer.advance(Duration::from_secs(9));
	served.new_block(3);
	assert_eq!(leased(&hub, At::Block(served.block(3))), Ok(served.block(3)));
	assert_eq!(served.unpins(), Vec::<Vec<H256>>::new());

	served.timer.advance(Duration::from_secs(1));
	served.new_block(4);

	wait_until(|| served.unpins().len() == 1, "the hub unpins what is due");
	assert_eq!(served.unpins(), vec![vec![served.block(1).hash, fork]]);
}

#[test]
fn a_leased_block_is_not_unpinned() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let leasing = run_call(&hub, At::Finalized, "read");
	wait_until(|| served.calls().len() == 1, "the operation starts on block 1");

	served.new_block(2);
	served.finalized(&[2], &[]);
	served.wait_for_finalized(&hub, 2);
	served.timer.advance(Duration::from_secs(10));
	served.new_block(3);
	assert_eq!(leased(&hub, At::Block(served.block(3))), Ok(served.block(3)));
	assert_eq!(served.unpins(), Vec::<Vec<H256>>::new());

	served.end_operation();
	assert_eq!(leasing.finish(), Ok(vec![b"read".to_vec()]));
	// The hub has taken the release once it answers a later command.
	served.wait_for_finalized(&hub, 2);
	served.new_block(4);

	wait_until(|| served.unpins().len() == 1, "the hub unpins the released block");
	assert_eq!(served.unpins(), vec![vec![served.block(1).hash]]);
}

#[test]
fn best_starts_as_the_newest_initialized_block() {
	let served = serve(Node { initialized: vec![1, 2], ..Node::default() });
	let hub = served.hub();

	let heads = finish(ANSWER_WAIT, hub.current());

	assert_eq!(heads, Ok(Heads { finalized: served.block(2), best: served.block(2) }));
	assert_eq!(leased(&hub, At::Best), Ok(served.block(2)));
}

#[test]
fn heads_keep_coming_across_a_reopen_and_end_when_a_reopen_fails() {
	let served = serve(Node::default());
	let hub = served.hub();
	let mut best = hub.heads(WatchedHead::Best);
	let mut finalized = hub.heads(WatchedHead::Finalized);
	assert_eq!(next(&mut best), Some(served.block(1)));
	assert_eq!(next(&mut finalized), Some(served.block(1)));

	served.new_block(2);
	served.new_block(3);
	served.best(3);
	served.finalized(&[2, 3], &[]);
	assert_eq!(next(&mut best), Some(served.block(3)));
	assert_eq!(next(&mut finalized), Some(served.block(2)));
	assert_eq!(next(&mut finalized), Some(served.block(3)));

	served.script(|node| node.initialized = vec![5]);
	served.stop();
	served.pass_reopen_pause();
	assert_eq!(next(&mut best), Some(served.block(5)));
	assert_eq!(next(&mut finalized), Some(served.block(5)));

	served.script(|node| node.refuses_follows = true);
	served.stop();
	served.pass_reopen_pause();
	assert_eq!(next(&mut best), None);
	assert_eq!(next(&mut finalized), None);
}

/// Between a stop and the heads of the next follow the hub has no head to
/// give: the last follow's is behind the chain by however long the hub has
/// been without one.
#[test]
fn heads_asked_for_between_follows_wait_for_the_next_follow() {
	let served = serve(Node::default());
	let hub = served.hub();
	served.wait_for_finalized(&hub, 1);
	served.script(|node| node.initialized = vec![3]);
	served.stop();
	wait_until(
		|| served.timer.remaining().contains(&REOPEN_PAUSE),
		"the hub pauses before it reopens",
	);

	let heads = start(hub.current());
	thread::sleep(SETTLE);
	assert!(heads.is_running(), "the hub answered with the heads of a follow that ended");
	served.timer.advance(REOPEN_PAUSE);

	assert_eq!(heads.finish(), Ok(Heads { finalized: served.block(3), best: served.block(3) }));
}

/// A follow that cannot be opened fails a reader of the heads at once. A run
/// keeps waiting within its deadline, and the open that succeeds serves it
/// and the next reader of the heads.
#[test]
fn a_failed_open_fails_waiting_heads_at_once_and_leaves_a_run_to_the_next_open() {
	let served = serve(Node { refuses_follows: true, ..Node::default() });
	let hub = served.hub();
	let heads = hub.current();
	let runner = hub.clone();
	let run: Running<Read<HashAndNumber>> =
		start(async move { runner.run(At::Best, |lease| async move { Ok(lease.block()) }).await });

	let heads = finish(ANSWER_WAIT, heads);
	assert!(matches!(heads, Err(HubError::Unavailable(_))), "{heads:?}");
	assert_eq!(served.timer.now(), Duration::ZERO);

	served.script(|node| node.refuses_follows = false);
	served.pass_reopen_pause();
	assert_eq!(run.finish(), Ok(served.block(1)));
	let heads = finish(ANSWER_WAIT, hub.current());
	assert_eq!(heads, Ok(Heads { finalized: served.block(1), best: served.block(1) }));
}

/// The follow ends and a new one opens once the node has sent `event`, which
/// names a block the record cannot place.
fn ends_the_follow(event: impl FnOnce(&Served)) {
	let served = serve(Node::default());
	let hub = served.hub();
	served.wait_for_finalized(&hub, 1);

	event(&served);
	served.pass_reopen_pause();

	wait_until(|| served.follows() == 2, "the hub opens a new follow");
	assert_eq!(leased(&hub, At::Finalized), Ok(served.block(1)));
}

#[test]
fn a_new_block_with_an_unreported_parent_ends_the_follow() {
	ends_the_follow(|served| served.new_block(5));
}

#[test]
fn a_finalized_block_the_follow_never_reported_ends_the_follow() {
	ends_the_follow(|served| served.finalized(&[2], &[]));
}

/// A reader waiting for its first head sees a failed open as the stream
/// ending.
#[test]
fn heads_end_with_no_item_when_the_first_open_fails() {
	let served = serve(Node { refuses_follows: true, ..Node::default() });
	let hub = served.hub();

	let mut heads = hub.heads(WatchedHead::Finalized);

	assert_eq!(next(&mut heads), None);
}

/// A host that serves no chain.
struct RefusingProvider;

#[async_trait::async_trait]
impl RuntimeChainProvider for RefusingProvider {
	async fn connect(
		&self,
		_genesis_hash: Vec<u8>,
	) -> Result<Arc<dyn JsonRpcConnection>, RuntimeFailure> {
		Err(RuntimeFailure::host_failure("remote_chain_connect", "the host refuses this chain"))
	}
}

#[test]
fn a_refused_chain_fails_a_waiting_run_at_once() {
	let timer = Arc::new(ManualTimer::default());
	let chain = ChainRuntime::new(Arc::new(RefusingProvider), Spawner::for_test())
		.with_timer(timer.clone());
	let hub = chain.follow_hub(GENESIS).expect("the core scope has a hub");

	let run = leased(&hub, At::Best);
	let heads = finish(ANSWER_WAIT, hub.current());

	let Err(RunError::Hub(HubError::Refused(failure))) = run else {
		panic!("the run did not fail as refused: {run:?}");
	};
	assert_eq!(failure.kind(), RuntimeFailureKind::HostFailure);
	assert!(failure.to_string().contains("the host refuses this chain"), "{failure}");
	assert_eq!(heads, Err(HubError::Refused(failure)));
	assert_eq!(timer.now(), Duration::ZERO);
}

/// A header the node cannot give yet is read again after the backoff.
#[test]
fn a_null_header_is_read_again_after_the_backoff() {
	let served = serve(Node { null_headers: 1, ..Node::default() });
	let hub = served.hub();
	let heads = start(async move { hub.current().await });
	wait_until(|| served.sent("chainHead_v1_header").len() == 1, "the header is read");

	served.pass_reopen_pause();

	assert_eq!(heads.finish(), Ok(Heads { finalized: served.block(1), best: served.block(1) }));
	assert_eq!(served.sent("chainHead_v1_header").len(), 2);
	assert_eq!(served.follows(), 1);
}

/// With its runtime and every handle gone, the task ends.
#[test]
fn dropping_the_runtime_ends_its_hub_and_unfollows() {
	let Served { provider, chain, node: _node, timer: _timer } = serve(Node::default());
	let hub = chain.follow_hub(GENESIS).expect("the core scope has a hub");
	finish(ANSWER_WAIT, hub.current()).expect("the follow opens");

	drop(hub);
	drop(chain);

	wait_until(|| sent_count(&provider, "chainHead_v1_unfollow") == 1, "the hub unfollows");
	// The task held the last handle on the connection.
	wait_until(|| provider.sender.lock().unwrap().is_none(), "the hub's task ends");
}

/// A handle that outlives the runtime does not keep the task, which ends at
/// its next wake.
#[test]
fn a_hub_whose_runtime_is_dropped_ends_at_its_next_wake() {
	let served = serve(Node::default());
	let hub = served.hub();
	finish(ANSWER_WAIT, hub.current()).expect("the follow opens");
	let Served { provider, chain, node, timer: _timer } = served;
	let follow = node.lock().unwrap().follow();

	drop(chain);
	let event = json!({"event": "bestBlockChanged", "bestBlockHash": H256::zero()});
	notification_sender(&provider)
		.unbounded_send(follow_event(&follow, event))
		.unwrap();

	wait_until(|| sent_count(&provider, "chainHead_v1_unfollow") == 1, "the hub unfollows");
	wait_until(|| provider.sender.lock().unwrap().is_none(), "the hub's task ends");
	assert_eq!(leased(&hub, At::Best), Err(RunError::Hub(HubError::Stopped)));
}

/// A hub is only handed out to the core scope while it is live.
#[test]
fn a_released_core_scope_has_no_hub() {
	let served = serve(Node::default());
	served.chain.release_scope();

	let failure = served.chain.follow_hub(GENESIS).err().expect("no hub");

	assert_eq!(failure.kind(), RuntimeFailureKind::Unavailable);
}

/// A hold on `hub`, which answers once the hub has registered it.
fn hold(hub: &FollowHub) -> HubHold {
	finish(ANSWER_WAIT, hub.hold_finalized()).expect("the hub registers the hold")
}

fn hashes(extrinsics: &[&[u8]]) -> Vec<H256> {
	extrinsics.iter().map(|extrinsic| H256(blake2_256(extrinsic))).collect()
}

/// A finalized block under a hold is read once while the follow still pins
/// it, and what was read answers once the node has let go of the block.
#[test]
fn a_held_finalized_block_is_read_once_before_its_unpin_and_answers_after_it() {
	let mut node = Node::default();
	let second = node.block(2);
	node.bodies.insert(second.hash, vec![b"first".to_vec(), b"second".to_vec()]);
	node.events.insert(second.hash, b"events".to_vec());
	let served = serve(node);
	let hub = served.hub();
	let _hold = hold(&hub);
	served.wait_for_scan(1);

	served.finalize_each(2, 3);
	served.wait_for_scan(3);
	served.timer.advance(Duration::from_secs(10));
	served.new_block(4);
	wait_until(|| served.unpins().concat().contains(&second.hash), "the hub unpins the block");
	let reads_before = (served.scans_of(2), sent_count(&served.provider, "chainHead_v1_header"));

	let scanned = served.scanned(&hub, 2).expect("the record holds the block");
	let at_height = finish(ANSWER_WAIT, hub.at_height(2));
	let number = finish(ANSWER_WAIT, hub.number_of(second.hash));

	assert_eq!(scanned.block, second);
	assert_eq!(scanned.extrinsics, hashes(&[b"first", b"second"]));
	assert_eq!(scanned.events, b"events".to_vec());
	assert_eq!(scanned.spec_version, Some(1));
	assert_eq!(at_height, Ok(AtHeight::Block(second.hash)));
	assert_eq!(number, Ok(Some(2)));
	assert_eq!(reads_before, ((1, 1), 1));
	assert_eq!(
		(served.scans_of(2), sent_count(&served.provider, "chainHead_v1_header")),
		((1, 1), 1)
	);
	// Both reads were sent before the unpin that names the block.
	let sent = served.provider.sent.lock().unwrap();
	let position = |wanted: &dyn Fn(&str) -> bool| sent.iter().position(|request| wanted(request));
	let named = format!("{:?}", second.hash);
	let unpinned =
		position(&|request| request.contains("chainHead_v1_unpin") && request.contains(&named));
	let last_read = sent
		.iter()
		.rposition(|request| !request.contains("chainHead_v1_unpin") && request.contains(&named));
	assert!(last_read < unpinned, "a read of the block followed its unpin");
}

/// The finalized block the hub holds when a hold arrives is scanned, and so
/// is the newest block a new follow starts from.
#[test]
fn the_head_at_hold_time_and_the_head_of_a_new_follow_are_scanned() {
	let served = serve(Node::default());
	let hub = served.hub();
	served.wait_for_finalized(&hub, 1);
	assert_eq!(served.scans_of(1), (0, 0));

	let _hold = hold(&hub);
	served.wait_for_scan(1);
	served.script(|node| node.initialized = vec![2, 3]);
	served.stop();
	served.pass_reopen_pause();
	served.wait_for_scan(3);

	assert!(served.scanned(&hub, 1).is_some());
	assert!(served.scanned(&hub, 3).is_some());
	assert_eq!(served.scans_of(2), (0, 0));
}

/// A hold taken before the follow has reported anything opens the follow and
/// keeps blocks from the first one it reports.
#[test]
fn a_hold_taken_on_a_cold_hub_is_scanned_from_the_first_block_reported() {
	let served = serve(Node::default());
	let hub = served.hub();

	let _hold = hold(&hub);
	served.wait_for_scan(1);
	served.finalize_each(2, 2);
	served.wait_for_scan(2);

	assert_eq!(served.follows(), 1);
	assert!(served.scanned(&hub, 1).is_some());
	assert!(served.scanned(&hub, 2).is_some());
}

/// A new follow that starts below the block an open hold opened at lowers
/// the hold's floor to it, so the blocks from there on are kept.
#[test]
fn a_follow_that_restarts_lower_is_scanned_under_an_open_hold() {
	let served = serve(Node { initialized: vec![3], ..Node::default() });
	let hub = served.hub();
	let _hold = hold(&hub);
	served.wait_for_scan(3);

	served.script(|node| node.initialized = vec![2]);
	served.stop();
	served.pass_reopen_pause();
	served.wait_for_scan(2);

	assert!(served.scanned(&hub, 2).is_some());
	assert!(served.scanned(&hub, 3).is_some());
}

#[test]
fn no_block_is_read_without_a_hold() {
	let served = serve(Node::default());
	let hub = served.hub();
	served.wait_for_finalized(&hub, 1);

	served.finalize_each(2, 3);
	served.wait_for_finalized(&hub, 3);
	thread::sleep(SETTLE);

	assert_eq!(sent_count(&served.provider, "chainHead_v1_body"), 0);
	assert_eq!(sent_count(&served.provider, "chainHead_v1_storage"), 0);
	assert_eq!(served.scanned(&hub, 2), None);
}

/// Dropping the last hold drops what was scanned and ends the scanning.
#[test]
fn a_dropped_hold_drops_the_record_and_ends_the_scanning() {
	let served = serve(Node::default());
	let hub = served.hub();
	let held = hold(&hub);
	served.wait_for_scan(1);
	served.finalize_each(2, 2);
	served.wait_for_scan(2);
	assert!(served.scanned(&hub, 2).is_some());

	drop(held);
	// The hub answers in the order it was asked, so the release is in.
	assert_eq!(served.scanned(&hub, 2), None);
	served.finalize_each(3, 3);
	served.wait_for_finalized(&hub, 3);
	thread::sleep(SETTLE);

	assert_eq!(served.scans_of(3), (0, 0));
}

#[test]
fn a_finalized_event_with_several_blocks_scans_each() {
	let served = serve(Node::default());
	let hub = served.hub();
	let _hold = hold(&hub);
	served.wait_for_scan(1);

	for number in 2..=4 {
		served.new_block(number);
	}
	served.finalized(&[2, 3, 4], &[]);

	for number in 2..=4 {
		served.wait_for_scan(number);
		assert_eq!(
			served.scanned(&hub, number).map(|scanned| scanned.block),
			Some(served.block(number))
		);
	}
}

/// A block whose read fails is left out, and reading goes on with the next.
#[test]
fn a_failed_scan_read_leaves_its_block_out_and_later_ones_in() {
	let mut node = Node::default();
	let failing = node.block(2).hash;
	node.failing_bodies.insert(failing);
	let served = serve(node);
	let hub = served.hub();
	let _hold = hold(&hub);
	served.wait_for_scan(1);

	served.finalize_each(2, 3);
	served.wait_for_scan(3);

	assert_eq!(served.scanned(&hub, 2), None);
	assert!(served.scanned(&hub, 3).is_some());
	// The height is still known from the follow, with nothing read of it.
	assert_eq!(finish(ANSWER_WAIT, hub.at_height(2)), Ok(AtHeight::Block(failing)));
}

/// A reader of a block whose scan is in flight gets what the scan read,
/// instead of starting reads of its own.
#[test]
fn a_reader_during_a_scan_read_waits_for_it() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let _hold = hold(&hub);
	served.wait_for_scan(1);
	let first = served.block(1);

	let reader = {
		let hub = hub.clone();
		start(async move { hub.scanned(first.hash).await })
	};
	thread::sleep(SETTLE);
	assert!(reader.is_running(), "the reader was answered before the scan ended");
	served.end_operation();
	served.end_operation();

	assert_eq!(
		reader.finish().map(|scanned| scanned.map(|scanned| scanned.block)),
		Ok(Some(first))
	);
	assert_eq!(served.scans_of(1), (1, 1));
}

#[test]
fn scanning_stops_past_the_last_block_of_a_hold() {
	let served = serve(Node::default());
	let hub = served.hub();
	let held = hold(&hub);
	served.wait_for_scan(1);

	held.update(Some(1), Some(2));
	// The hub answers in the order it was asked, so the update is in.
	assert!(served.scanned(&hub, 1).is_some());
	served.finalize_each(2, 3);
	served.wait_for_finalized(&hub, 3);
	thread::sleep(SETTLE);

	assert_eq!(served.scans_of(2), (1, 1));
	assert_eq!(served.scans_of(3), (0, 0));
}

/// Raising the floor of a hold drops the scanned blocks below it.
#[test]
fn a_raised_floor_drops_the_blocks_below_it() {
	let served = serve(Node::default());
	let hub = served.hub();
	let held = hold(&hub);
	served.wait_for_scan(1);
	served.finalize_each(2, 3);
	served.wait_for_scan(3);

	held.update(Some(3), Some(8));

	wait_until(|| served.scanned(&hub, 2).is_none(), "the hub drops the block below the floor");
	assert_eq!(served.scanned(&hub, 1), None);
	assert!(served.scanned(&hub, 3).is_some());
}

/// A hold with no last block is read for 256 blocks past the one it opened
/// at, so a holder that never closes it does not have the chain read forever.
#[test]
fn an_open_hold_is_scanned_for_a_bounded_number_of_blocks() {
	let served = serve(Node::with_blocks(260));
	let hub = served.hub();
	let _hold = hold(&hub);
	served.wait_for_scan(1);

	served.finalize_each(2, 259);
	served.wait_for_scan(257);
	served.wait_for_finalized(&hub, 259);
	thread::sleep(SETTLE);

	assert_eq!(served.scans_of(258), (0, 0));
	assert_eq!(served.scans_of(259), (0, 0));
}

/// Scan reads take at most 6 of the hub's slots, and a read of the core's own
/// queued behind waiting scan reads starts ahead of them.
#[test]
fn scan_reads_take_at_most_six_slots_and_other_reads_pass_them() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let _hold = hold(&hub);
	served.wait_for_scan(1);
	let scan_reads = || {
		sent_count(&served.provider, "chainHead_v1_body") +
			sent_count(&served.provider, "chainHead_v1_storage")
	};

	for number in 2..=4 {
		served.new_block(number);
	}
	served.finalized(&[2, 3, 4], &[]);
	wait_until(|| scan_reads() == 6, "the first scan reads start");
	thread::sleep(SETTLE);
	assert_eq!(scan_reads(), 6, "a scan read started past the scan slots");
	let functions: Vec<String> = (0..6).map(named).collect();
	let functions: Vec<&str> = functions.iter().map(String::as_str).collect();
	let _calls = run_calls(&hub, At::Best, &functions);

	wait_until(|| served.calls().len() == 6, "the core's own reads start");
	assert_eq!(scan_reads(), 6);
	served.end_operation();
	wait_until(|| scan_reads() == 7, "a scan read takes the slot a scan read freed");
	assert_eq!(served.node.lock().unwrap().most_running, 12);
}

/// A scan the node never finishes ends at the deadline: its block is left
/// out, its reads are stopped and the block can be unpinned.
#[test]
fn a_scan_past_the_deadline_leaves_its_block_out_and_stops_its_reads() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	let _hold = hold(&hub);
	served.wait_for_scan(1);

	served.timer.advance(DEADLINE);

	wait_until(
		|| sent_count(&served.provider, "chainHead_v1_stopOperation") == 2,
		"the hub stops both reads of the scan",
	);
	assert_eq!(served.scanned(&hub, 1), None);
}

/// The metadata an outcome is decoded with is resolved when it is asked for,
/// through the one download every reader shares.
#[test]
fn metadata_by_spec_version_is_downloaded_once_at_a_pinned_block() {
	let served = serve(Node::default());
	let hub = served.hub();
	served.wait_for_finalized(&hub, 1);

	let first = finish(ANSWER_WAIT, hub.metadata_for(1));
	let again = finish(ANSWER_WAIT, hub.metadata_for(1));
	let unknown = finish(ANSWER_WAIT, hub.metadata_for(2));

	assert!(first.is_ok_and(|metadata| metadata.pallet_by_name("System").is_some()));
	assert!(again.is_ok());
	assert!(matches!(unknown, Err(HubError::Failed(_))), "{unknown:?}");
	let downloads = served
		.calls()
		.iter()
		.filter(|function| *function == "Metadata_metadata_at_version")
		.count();
	assert_eq!(downloads, 1);
}

/// A metadata download the node never finishes ends at the deadline: its
/// reader is answered, its call is stopped, and the next reader starts a new
/// download.
#[test]
fn a_metadata_download_past_the_deadline_ends_and_stops_its_call() {
	let served = serve(Node { holds_operations: true, ..Node::default() });
	let hub = served.hub();
	served.wait_for_finalized(&hub, 1);
	let reader = hub.clone();
	let metadata = start(async move { reader.metadata_for(1).await });
	wait_until(|| served.calls().len() == 1, "the download starts");

	served.timer.advance(DEADLINE);

	assert_eq!(metadata.finish().err(), Some(HubError::Deadline));
	wait_until(
		|| served.sent("chainHead_v1_stopOperation").len() == 1,
		"the hub stops the download's call",
	);
	let _again = start(async move { hub.metadata_for(1).await });
	wait_until(|| served.calls().len() == 2, "a new download starts");
}
