use core::time::Duration;
use std::{
	collections::{HashMap, HashSet},
	sync::{Arc, Mutex},
};

use futures::{StreamExt, executor::block_on};
use parity_scale_codec::Encode;
use serde_json::{Value, json};
use sp_crypto_hashing::blake2_256;
use subxt::{
	config::substrate::{Digest, SubstrateHeader},
	tx::{TransactionInvalid, ValidationResult},
	utils::H256,
};

use super::{
	BlockBackend, ChainHeads, DispatchOutcome, EncodedExtrinsic, HashAndNumber, HeadEvent, Heads,
	TxSubmitter, TxValidator, WatchEvent,
};
use crate::{
	Spawner,
	chain_runtime::{ChainRuntime, RuntimeFailureKind, system_events_key},
	host_internal::extrinsic::tests::{
		BULLETIN_METADATA_BYTES, bulletin_chain_state, runtime_call_serving_metadata, system_events,
	},
	test_support::{ANSWER_WAIT, ScriptedProvider, finish, notification_sender},
	time::ManualTimer,
};

mod evm_contract_caller;
mod live_extrinsic_builder;
mod live_storage_watch;

pub use live_storage_watch::{
	bundled_paseo_next_v2, live_asset_hub, live_asset_hub_genesis, live_chains, tokio_spawner,
};
mod watched_storage;

const GENESIS: H256 = H256([0xab; 32]);
const STORAGE_SUBSCRIPTION: &str = "storage";

/// A linear chain the scripted node serves over both the legacy methods and
/// chainHead, plus the scripted outcome of validation and submission.
pub struct Node {
	headers: Vec<SubstrateHeader<H256>>,
	finalized: u64,
	best: u64,
	bodies: HashMap<H256, Vec<Vec<u8>>>,
	events: HashMap<H256, Vec<u8>>,
	/// Storage values `state_queryStorageAt` answers, by block and key.
	storage: HashMap<H256, HashMap<Vec<u8>, Vec<u8>>>,
	/// Keys `state_queryStorageAt` leaves out of its answer.
	unanswered_keys: HashSet<Vec<u8>>,
	/// Heights `chain_getBlockHash` answers `null` for although they exist,
	/// as a light client does for every height it cannot verify.
	unservable_heights: HashSet<u64>,
	/// Blocks whose header the node serves but whose body it answers `null`
	/// for, as a pruned or light node does.
	unservable_bodies: HashSet<H256>,
	validation: Validation,
	/// Follow events announcing the blocks the submitted extrinsic lands in;
	/// the chainHead backend reports an inclusion only once it saw the block.
	follow_events: Vec<Value>,
	watch_events: Vec<Value>,
	/// The follows the node holds open. Every one hears of every block.
	follows: Vec<String>,
	/// Follows opened so far. The newest is `follow-<count>`.
	follow_count: usize,
	/// Blocks some follow has been told of with a `newBlock`.
	announced: HashSet<H256>,
	next_operation: usize,
	/// Whether a chainHead operation is left running until a test ends it.
	pub holds_operations: bool,
	/// The slots of each operation started and neither ended nor stopped.
	running: HashMap<String, usize>,
	/// The most slots running at once.
	pub most_running: usize,
	/// The frames that end the operations left running.
	held: Vec<String>,
	/// Whether a `stopOperation` is left unanswered until a test answers it.
	pub holds_stops: bool,
	/// The answer to each `stopOperation` left unanswered.
	held_stops: Vec<String>,
	/// The `RuntimeMetadataPrefixed` bytes the node serves, the bulletin
	/// fixture unless a test sets another.
	pub metadata: &'static [u8],
	/// What `system_accountNextIndex` answers for every account.
	pub account_next_index: u64,
}

impl Node {
	/// Blocks `0..=best`, with `finalized` finalized, no bodies and no events.
	pub fn new(finalized: u64, best: u64) -> Self {
		let mut headers: Vec<SubstrateHeader<H256>> = Vec::new();
		for number in 0..=best {
			let parent_hash = headers.last().map_or_default(header_hash);
			headers.push(header(number, parent_hash));
		}
		Self {
			headers,
			finalized,
			best,
			bodies: HashMap::new(),
			events: HashMap::new(),
			storage: HashMap::new(),
			unanswered_keys: HashSet::new(),
			unservable_heights: HashSet::new(),
			unservable_bodies: HashSet::new(),
			validation: Validation::Valid,
			follow_events: Vec::new(),
			watch_events: Vec::new(),
			follows: Vec::new(),
			follow_count: 0,
			announced: HashSet::new(),
			next_operation: 0,
			holds_operations: false,
			running: HashMap::new(),
			most_running: 0,
			held: Vec::new(),
			holds_stops: false,
			held_stops: Vec::new(),
			metadata: BULLETIN_METADATA_BYTES,
			account_next_index: 0,
		}
	}

	/// Ends every follow with a `stop` event, as a node that drops them does.
	pub fn stop_follows(&mut self) -> Vec<String> {
		let frames = self.announce(json!({"event": "stop"}));
		self.follows.clear();
		self.running.clear();
		self.held.clear();
		frames
	}

	/// The slots of the operations the node is running.
	pub fn running_slots(&self) -> usize {
		self.running.values().sum()
	}

	/// Ends every operation left running, with the frames that end them.
	pub fn end_operations(&mut self) -> Vec<String> {
		self.running.clear();
		core::mem::take(&mut self.held)
	}

	/// The answers to the `stopOperation` requests left unanswered.
	pub fn answer_stops(&mut self) -> Vec<String> {
		core::mem::take(&mut self.held_stops)
	}

	/// The block at `number`.
	pub fn block(&self, number: u64) -> HashAndNumber {
		HashAndNumber {
			hash: header_hash(
				&self.headers[usize::try_from(number).expect("block number fits in usize")],
			),
			number,
		}
	}

	fn header_at(&self, hash: &Value) -> Option<&SubstrateHeader<H256>> {
		let hash = parse_hash(hash)?;
		self.headers.iter().find(|header| header_hash(header) == hash)
	}

	/// `event` as a frame for each open follow. A `newBlock` the follows have
	/// already been told of is left out.
	pub fn announce(&mut self, event: Value) -> Vec<String> {
		if event["event"] == "newBlock" {
			let hash = parse_hash(&event["blockHash"]).unwrap();
			if !self.announced.insert(hash) {
				return Vec::new();
			}
		}
		self.follows.iter().map(|follow| follow_event(follow, event.clone())).collect()
	}

	/// Opens a follow: its id, its `initialized` event at the finalized
	/// block, and every block above that up to the best one.
	fn open_follow(&mut self, response: impl Fn(Value) -> String) -> Vec<String> {
		self.follow_count += 1;
		let follow = format!("follow-{}", self.follow_count);
		self.follows.push(follow.clone());
		let event = |event: Value| follow_event(&follow, event);
		let mut frames = vec![
			response(json!(follow)),
			event(json!({
				"event": "initialized",
				"finalizedBlockHashes": [self.block(self.finalized).hash],
				"finalizedBlockRuntime": {"type": "valid", "spec": {
					"specName": "bulletin",
					"implName": "bulletin",
					"specVersion": 1,
					"implVersion": 1,
					"transactionVersion": 1,
					"apis": {}
				}}
			})),
		];
		for number in self.finalized + 1..=self.best {
			let (block, parent) = (self.block(number).hash, self.block(number - 1).hash);
			self.announced.insert(block);
			frames.push(event(json!({
				"event": "newBlock",
				"blockHash": block,
				"parentBlockHash": parent,
				"newRuntime": null
			})));
		}
		if self.best > self.finalized {
			let best = self.block(self.best).hash;
			frames.push(event(json!({"event": "bestBlockChanged", "bestBlockHash": best})));
		}
		frames
	}

	/// Starts a chainHead operation taking `slots` and ends it, unless the
	/// node holds its operations: the reply that names it, then `end`, the
	/// events that end it, on the follow that asked.
	fn operation(
		&mut self,
		params: &Value,
		response: impl Fn(Value) -> String,
		slots: usize,
		end: impl FnOnce(&str) -> Vec<Value>,
	) -> Vec<String> {
		self.next_operation += 1;
		let operation_id = format!("operation-{}", self.next_operation);
		let follow = params[0].as_str().unwrap();
		let mut frames = vec![response(json!({"result": "started", "operationId": operation_id}))];
		let ended = end(&operation_id).into_iter().map(|event| follow_event(follow, event));
		if self.holds_operations {
			self.held.extend(ended);
			self.running.insert(operation_id, slots);
			self.most_running = self.most_running.max(self.running_slots());
		} else {
			frames.extend(ended);
		}
		frames
	}

	/// What a `chainHead_v1_storage` read of `items` at `at` finds: the
	/// values the node holds, with `System.Events` among them.
	fn storage_items(&self, at: &Value, items: &Value) -> Vec<Value> {
		let at = parse_hash(at).unwrap();
		items
			.as_array()
			.unwrap()
			.iter()
			.filter_map(|item| {
				let key = hex::decode(item["key"].as_str()?.trim_start_matches("0x")).ok()?;
				let value = if key == system_events_key() {
					self.events.get(&at)
				} else {
					self.storage.get(&at).and_then(|stored| stored.get(&key))
				}?;
				Some(json!({"key": item["key"], "value": format!("0x{}", hex::encode(value))}))
			})
			.collect()
	}

	fn runtime_call(&self, method: &str, at: &Value) -> Vec<u8> {
		if method != "TaggedTransactionQueue_validate_transaction" {
			return runtime_call_serving_metadata(self.metadata, method).unwrap();
		}
		let valid = match self.validation {
			Validation::Valid => true,
			Validation::Invalid => false,
			Validation::ValidOnlyAtBest => parse_hash(at) == Some(self.block(self.best).hash),
		};
		validation_output(valid)
	}

	/// `state_queryStorageAt`: one change set at the requested block.
	fn query_storage_at(&self, params: &Value) -> Value {
		let at = parse_hash(&params[1]).unwrap();
		json!([self.change_set_of_keys_at(&params[0], at)])
	}

	/// The first `state_subscribeStorage` notification, at the best block.
	fn initial_storage_notification(&self, params: &Value) -> String {
		let best = self.block(self.best).hash;
		storage_notification(self.change_set_of_keys_at(&params[0], best))
	}

	/// A change set holding every one of `keys` the node answers for at `at`,
	/// with `null` for the absent ones.
	fn change_set_of_keys_at(&self, keys: &Value, at: H256) -> Value {
		let stored = self.storage.get(&at);
		let changes: Vec<Value> = keys
			.as_array()
			.unwrap()
			.iter()
			.map(|key| hex::decode(key.as_str().unwrap().trim_start_matches("0x")).unwrap())
			.filter(|key| !self.unanswered_keys.contains(key))
			.map(|key| {
				let value = stored.and_then(|stored| stored.get(&key));
				let value = value.map(|value| format!("0x{}", hex::encode(value)));
				json!([format!("0x{}", hex::encode(&key)), value])
			})
			.collect();
		json!({"block": at, "changes": changes})
	}

	fn respond(&mut self, request: &str) -> Vec<String> {
		let request: Value = serde_json::from_str(request).unwrap();
		let id = request["id"].clone();
		let params = &request["params"];
		let response =
			|result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
		match request["method"].as_str().unwrap() {
			"chain_getBlockHash" => {
				let number = match &params[0] {
					Value::Null => Some(self.best),
					Value::Number(number) => number.as_u64(),
					Value::String(hex) => {
						u64::from_str_radix(hex.trim_start_matches("0x"), 16).ok()
					},
					other => panic!("unexpected block number {other}"),
				};
				let hash = number
					.filter(|number| {
						*number <= self.best && !self.unservable_heights.contains(number)
					})
					.map(|number| json!(self.block(number).hash));
				vec![response(hash.unwrap_or(Value::Null))]
			},
			"chain_getHeader" => {
				let header = match &params[0] {
					Value::Null => self.headers.last(),
					hash => self.header_at(hash),
				};
				vec![response(json!(header))]
			},
			"chain_getBlock" => {
				let block = self
					.header_at(&params[0])
					.filter(|header| !self.unservable_bodies.contains(&header_hash(header)))
					.map(|header| {
						let extrinsics: Vec<String> = self
							.bodies
							.get(&header_hash(header))
							.into_iter()
							.flatten()
							.map(|extrinsic| format!("0x{}", hex::encode(extrinsic)))
							.collect();
						json!({"block": {"header": header, "extrinsics": extrinsics}, "justifications": null})
					});
				vec![response(block.unwrap_or(Value::Null))]
			},
			"chain_getFinalizedHead" => vec![response(json!(self.block(self.finalized).hash))],
			"system_accountNextIndex" => vec![response(json!(self.account_next_index))],
			"state_call" => {
				let output = self.runtime_call(params[0].as_str().unwrap(), &params[2]);
				vec![response(json!(format!("0x{}", hex::encode(output))))]
			},
			"state_getStorage" => {
				let events = parse_hash(&params[1])
					.and_then(|at| self.events.get(&at))
					.map(|events| json!(format!("0x{}", hex::encode(events))));
				vec![response(events.unwrap_or(Value::Null))]
			},
			"state_queryStorageAt" => vec![response(self.query_storage_at(params))],
			"state_subscribeStorage" => {
				vec![
					response(json!(STORAGE_SUBSCRIPTION)),
					self.initial_storage_notification(params),
				]
			},
			"chainHead_v1_follow" => self.open_follow(response),
			"chainHead_v1_unfollow" => {
				self.follows.retain(|follow| *follow != params[0]);
				vec![response(Value::Null)]
			},
			"chainHead_v1_header" => {
				let header = self
					.header_at(&params[1])
					.map(|header| json!(format!("0x{}", hex::encode(header.encode()))));
				vec![response(header.unwrap_or(Value::Null))]
			},
			"chainHead_v1_call" => {
				let output = self.runtime_call(params[2].as_str().unwrap(), &params[1]);
				self.operation(params, response, 1, |operation_id| {
					vec![json!({
						"event": "operationCallDone",
						"operationId": operation_id,
						"output": format!("0x{}", hex::encode(output))
					})]
				})
			},
			"chainHead_v1_body" => {
				let body = self
					.header_at(&params[1])
					.map(header_hash)
					.filter(|block| !self.unservable_bodies.contains(block))
					.map(|block| {
						let extrinsics = self.bodies.get(&block).into_iter().flatten();
						extrinsics
							.map(|extrinsic| format!("0x{}", hex::encode(extrinsic)))
							.collect::<Vec<_>>()
					});
				self.operation(params, response, 1, |operation_id| {
					vec![match body {
						Some(body) => json!({
							"event": "operationBodyDone", "operationId": operation_id, "value": body
						}),
						None => {
							json!({"event": "operationInaccessible", "operationId": operation_id})
						},
					}]
				})
			},
			"chainHead_v1_storage"
				if params[2].as_array().unwrap().iter().all(|item| item["type"] == "value") =>
			{
				let items = self.storage_items(&params[1], &params[2]);
				let slots = params[2].as_array().unwrap().len();
				self.operation(params, response, slots, |operation| {
					vec![
						json!({"event": "operationStorageItems", "operationId": operation, "items": items}),
						json!({"event": "operationStorageDone", "operationId": operation}),
					]
				})
			},
			"transactionWatch_v1_submitAndWatch" => {
				let mut frames = vec![response(json!("tx-1"))];
				for event in self.follow_events.clone() {
					frames.extend(self.announce(event));
				}
				frames.extend(self.watch_events.iter().map(|event| {
					json!({
						"jsonrpc": "2.0",
						"method": "transactionWatch_v1_watchEvent",
						"params": {"subscription": "tx-1", "result": event}
					})
					.to_string()
				}));
				frames
			},
			"chainHead_v1_stopOperation" => {
				self.running.remove(params[1].as_str().unwrap());
				if self.holds_stops {
					self.held_stops.push(response(Value::Null));
					return Vec::new();
				}
				vec![response(Value::Null)]
			},
			"state_unsubscribeStorage" |
			"chainHead_v1_unpin" |
			"chainHead_v1_continue" |
			"transactionWatch_v1_unwatch" => vec![response(Value::Null)],
			other => {
				vec![
					json!({
						"jsonrpc": "2.0",
						"id": id,
						"error": {"code": -32601, "message": format!("unexpected method {other}")}
					})
					.to_string(),
				]
			},
		}
	}
}

/// What `TaggedTransactionQueue_validate_transaction` answers.
#[derive(Clone)]
enum Validation {
	Valid,
	Invalid,
	/// Valid against the best block's state only, like a transaction whose
	/// mortality is anchored above the finalized block.
	ValidOnlyAtBest,
}

fn header(number: u64, parent_hash: H256) -> SubstrateHeader<H256> {
	SubstrateHeader {
		parent_hash,
		number,
		state_root: H256::zero(),
		extrinsics_root: H256::zero(),
		digest: Digest::default(),
	}
}

/// Blake2-256 of the SCALE header: the hash the chain gives the block.
fn header_hash(header: &SubstrateHeader<H256>) -> H256 {
	H256(blake2_256(&header.encode()))
}

fn parse_hash(value: &Value) -> Option<H256> {
	let bytes = hex::decode(value.as_str()?.trim_start_matches("0x")).ok()?;
	(bytes.len() == 32).then(|| H256::from_slice(&bytes))
}

fn follow_event(follow: &str, result: Value) -> String {
	json!({
		"jsonrpc": "2.0",
		"method": "chainHead_v1_followEvent",
		"params": {"subscription": follow, "result": result}
	})
	.to_string()
}

/// A `state_storage` notification of `change_set`.
fn storage_notification(change_set: Value) -> String {
	json!({
		"jsonrpc": "2.0",
		"method": "state_storage",
		"params": {"subscription": STORAGE_SUBSCRIPTION, "result": change_set}
	})
	.to_string()
}

/// `TaggedTransactionQueue_validate_transaction` output: a valid transaction,
/// or `Invalid(Payment)`.
fn validation_output(valid: bool) -> Vec<u8> {
	if !valid {
		return vec![1, 0, 1];
	}
	let mut output = vec![0];
	0u64.encode_to(&mut output);
	Vec::<Vec<u8>>::new().encode_to(&mut output);
	Vec::<Vec<u8>>::new().encode_to(&mut output);
	64u64.encode_to(&mut output);
	true.encode_to(&mut output);
	output
}

/// A scripted node for `node` and the capabilities over it.
pub fn serve(node: Node) -> (Arc<Mutex<Node>>, Arc<ScriptedProvider>, ChainRuntime) {
	let node = Arc::new(Mutex::new(node));
	let scripted = node.clone();
	let provider = Arc::new(ScriptedProvider::with_frames(move |request| {
		scripted.lock().unwrap().respond(request)
	}));
	let chain = ChainRuntime::new(provider.clone(), Spawner::for_test());
	(node, provider, chain)
}

/// A host that builds every chain as V4.
pub struct V4OnlyHost;

impl crate::platform::ExtrinsicVersionHost for V4OnlyHost {}

/// A host that answers a fixed map of V5 chains.
pub struct FixedExtensionVersions(pub crate::platform::ExtensionVersionMap);

impl FixedExtensionVersions {
	/// A host that builds `genesis` as V5 on `extension_version`.
	pub fn one_chain(genesis: H256, extension_version: u8) -> Self {
		let chain =
			crate::platform::ChainExtensionVersion { genesis_hash: genesis.0, extension_version };
		Self(crate::platform::ExtensionVersionMap { chains: vec![chain] })
	}
}

#[async_trait::async_trait]
impl crate::platform::ExtrinsicVersionHost for FixedExtensionVersions {
	async fn transaction_extension_versions(
		&self,
	) -> Result<crate::platform::ExtensionVersionMap, truapi::latest::GenericError> {
		Ok(self.0.clone())
	}
}

/// An extrinsic service over a scripted node serving `metadata`, on a host
/// that builds that node's chain as V5 on `extension_version`.
pub fn extrinsic_service_serving(
	metadata: &'static [u8],
	extension_version: u8,
) -> super::ExtrinsicService {
	let mut node = Node::new(4, 6);
	node.metadata = metadata;
	let (_node, _provider, chain) = serve(node);
	let versions = FixedExtensionVersions::one_chain(GENESIS, extension_version);
	super::ExtrinsicService::over_chain(chain, Arc::new(versions))
}

/// How many requests for `method` the node received.
pub fn method_count(provider: &ScriptedProvider, method: &str) -> usize {
	provider
		.sent
		.lock()
		.unwrap()
		.iter()
		.filter(|request| request.contains(method))
		.count()
}

const TIMEOUT: Duration = Duration::from_secs(5);

/// A scripted node for `node` and the capabilities over it, on a clock the
/// test moves.
pub fn serve_timed(
	node: Node,
) -> (Arc<Mutex<Node>>, Arc<ScriptedProvider>, ChainRuntime, Arc<ManualTimer>) {
	let node = Arc::new(Mutex::new(node));
	let scripted = node.clone();
	let provider = Arc::new(ScriptedProvider::with_frames(move |request| {
		scripted.lock().unwrap().respond(request)
	}));
	let timer = Arc::new(ManualTimer::default());
	let chain = ChainRuntime::new(provider.clone(), Spawner::for_test()).with_timer(timer.clone());
	(node, provider, chain, timer)
}

/// Sends `event` on every follow `node` holds open, over the first
/// connection.
pub fn announce(node: &Mutex<Node>, provider: &ScriptedProvider, event: Value) {
	let frames = node.lock().unwrap().announce(event);
	let sender = notification_sender(provider);
	for frame in frames {
		sender.unbounded_send(frame).unwrap();
	}
}

/// The `finalized` event that finalizes the block at `number` alone.
pub fn finalized_event(node: &Mutex<Node>, number: u64) -> Value {
	let mut node = node.lock().unwrap();
	node.finalized = number;
	let finalized = node.block(number).hash;
	json!({"event": "finalized", "finalizedBlockHashes": [finalized], "prunedBlockHashes": []})
}

/// The `bestBlockChanged` event that makes the block at `number` best.
pub fn best_event(node: &Mutex<Node>, number: u64) -> Value {
	let best = node.lock().unwrap().block(number).hash;
	json!({"event": "bestBlockChanged", "bestBlockHash": best})
}

/// The method of every legacy request the core sent, in order. A read the
/// follow hub covers sends none.
fn legacy_requests(provider: &ScriptedProvider) -> Vec<String> {
	let sent = provider.sent.lock().unwrap();
	sent.iter()
		.filter_map(|request| {
			let request: Value = serde_json::from_str(request).ok()?;
			let method = request["method"].as_str()?;
			["chain_", "state_", "system_"]
				.iter()
				.any(|prefix| method.starts_with(prefix))
				.then(|| method.to_string())
		})
		.collect()
}

fn no_requests() -> Vec<String> {
	Vec::new()
}

/// Poll `events` on a thread and hand back the first `count` of them.
fn collect_in_background(
	mut events: futures::stream::BoxStream<
		'static,
		Result<HeadEvent, crate::chain_runtime::RuntimeFailure>,
	>,
	count: usize,
) -> std::sync::mpsc::Receiver<Vec<HeadEvent>> {
	let (sender, receiver) = std::sync::mpsc::channel();
	std::thread::spawn(move || {
		let received = block_on(async {
			let mut received = Vec::new();
			while received.len() < count {
				received.push(events.next().await.unwrap().unwrap());
			}
			received
		});
		let _ = sender.send(received);
	});
	receiver
}

fn extrinsic(tag: u8) -> EncodedExtrinsic {
	EncodedExtrinsic::new(vec![0x10, tag, tag, tag, tag])
}

#[test]
fn extrinsic_hash_is_the_hash_the_chain_reports() {
	let bytes = extrinsic(1).bytes().to_vec();
	let offline = bulletin_chain_state().client_at(0).unwrap();
	let chain_hash = offline.tx().from_bytes(bytes.clone()).hash();

	assert_eq!(EncodedExtrinsic::new(bytes).hash(), chain_hash);
}

#[test]
fn heads_reports_finalized_and_best_with_their_numbers() {
	let (node, provider, chain) = serve(Node::new(3, 5));
	let expected = {
		let node = node.lock().unwrap();
		Heads { finalized: node.block(3), best: node.block(5) }
	};

	assert_eq!(block_on(chain.heads(GENESIS)).unwrap(), expected);
	assert_eq!(block_on(chain.finalized_block(GENESIS)).unwrap(), expected.finalized);
	assert_eq!(legacy_requests(&provider), no_requests());
}

#[test]
fn block_hash_resolves_historical_heights_and_is_none_past_the_head() {
	// Blocks far behind the finalized head are exactly what chainHead cannot
	// serve and the durable engine's canonicality check needs.
	let (node, _, chain) = serve(Node::new(8, 9));
	let first = node.lock().unwrap().block(1).hash;

	assert_eq!(block_on(chain.block_hash(GENESIS, 1)).unwrap(), Some(first));
	assert_eq!(block_on(chain.block_hash(GENESIS, 42)).unwrap(), None);
}

/// The finalized block and the best chain above it are the follow's own.
#[test]
fn block_hash_from_the_finalized_block_up_is_read_from_the_follow() {
	let (node, provider, chain) = serve(Node::new(8, 10));
	let expected = [8, 9, 10].map(|number| Some(node.lock().unwrap().block(number).hash));
	block_on(chain.heads(GENESIS)).unwrap();

	let hashes = [8, 9, 10].map(|number| block_on(chain.block_hash(GENESIS, number)).unwrap());
	let past_the_head = block_on(chain.block_hash(GENESIS, 11)).unwrap();

	assert_eq!(hashes, expected);
	assert_eq!(past_the_head, None);
	assert_eq!(legacy_requests(&provider), no_requests());
}

#[test]
fn block_number_is_read_from_the_header_and_none_for_an_unknown_block() {
	let (node, _, chain) = serve(Node::new(3, 5));
	let fourth = node.lock().unwrap().block(4).hash;

	assert_eq!(block_on(chain.block_number(GENESIS, fourth)).unwrap(), Some(4));
	assert_eq!(block_on(chain.block_number(GENESIS, H256([7; 32]))).unwrap(), None);
}

#[test]
fn the_number_of_a_block_the_follow_pins_needs_no_legacy_read() {
	let (node, provider, chain) = serve(Node::new(3, 5));
	let blocks = [3, 4, 5].map(|number| node.lock().unwrap().block(number));
	block_on(chain.heads(GENESIS)).unwrap();

	let numbers = blocks.map(|block| block_on(chain.block_number(GENESIS, block.hash)).unwrap());

	assert_eq!(numbers, [Some(3), Some(4), Some(5)]);
	assert_eq!(legacy_requests(&provider), no_requests());
}

#[test]
fn extrinsic_hashes_follow_block_order_and_are_none_for_an_unknown_block() {
	let mut node = Node::new(3, 5);
	let at = node.block(4);
	node.bodies
		.insert(at.hash, vec![extrinsic(1).bytes().to_vec(), extrinsic(2).bytes().to_vec()]);
	let (_, provider, chain) = serve(node);

	let hashes = block_on(chain.extrinsic_hashes(GENESIS, at)).unwrap();
	let legacy_reads = legacy_requests(&provider);
	let unknown = HashAndNumber { hash: H256([7; 32]), number: 2 };
	let unknown = block_on(chain.extrinsic_hashes(GENESIS, unknown)).unwrap();

	assert_eq!(hashes, Some(vec![extrinsic(1).hash(), extrinsic(2).hash()]));
	assert_eq!(legacy_reads, no_requests());
	assert_eq!(unknown, None);
}

/// A block finalized before the follow opened is one the hub will never
/// report, so reading it goes to the legacy path without waiting out the
/// hub's deadline.
#[test]
fn a_block_below_the_follow_is_read_on_the_legacy_path_at_once() {
	let mut node = Node::new(3, 5);
	let at = node.block(2);
	node.bodies.insert(at.hash, vec![extrinsic(1).bytes().to_vec()]);
	node.events.insert(at.hash, system_events(&[(0, "ExtrinsicSuccess")]));
	let (_, provider, chain, _timer) = serve_timed(node);
	finish(ANSWER_WAIT, chain.finalized_block(GENESIS)).unwrap();

	let hashes = finish(ANSWER_WAIT, chain.extrinsic_hashes(GENESIS, at)).unwrap();
	let outcome = finish(ANSWER_WAIT, chain.dispatch_outcome(GENESIS, at, extrinsic(1).hash()));

	assert_eq!(hashes, Some(vec![extrinsic(1).hash()]));
	assert_eq!(outcome.unwrap(), Some(DispatchOutcome::Succeeded));
	let bodies = legacy_requests(&provider)
		.into_iter()
		.filter(|method| method == "chain_getBlock");
	assert_eq!(bodies.count(), 2);
}

#[test]
fn dispatch_outcome_reads_the_events_of_that_extrinsics_index() {
	// Events of every extrinsic share one storage value; reading another
	// extrinsic's event would report the wrong outcome.
	let mut node = Node::new(3, 5);
	let at = node.block(4);
	node.bodies
		.insert(at.hash, vec![extrinsic(1).bytes().to_vec(), extrinsic(2).bytes().to_vec()]);
	node.events
		.insert(at.hash, system_events(&[(0, "ExtrinsicSuccess"), (1, "ExtrinsicFailed")]));
	let (_, provider, chain) = serve(node);

	let outcomes = [extrinsic(1), extrinsic(2), extrinsic(3)]
		.map(|extrinsic| block_on(chain.dispatch_outcome(GENESIS, at, extrinsic.hash())).unwrap());

	let failed = DispatchOutcome::Failed("Some unknown error occurred.".to_string());
	assert_eq!(outcomes, [Some(DispatchOutcome::Succeeded), Some(failed), None],);
	assert_eq!(legacy_requests(&provider), no_requests());
}

#[test]
fn dispatch_outcome_without_a_dispatch_event_is_an_error() {
	// An included extrinsic always emits ExtrinsicSuccess or ExtrinsicFailed.
	// Missing both means the events can't be trusted, not that it failed.
	let mut node = Node::new(3, 5);
	let at = node.block(4);
	node.bodies.insert(at.hash, vec![extrinsic(1).bytes().to_vec()]);
	let (_, _, chain) = serve(node);

	assert!(block_on(chain.dispatch_outcome(GENESIS, at, extrinsic(1).hash())).is_err());
}

#[test]
fn head_events_report_finalized_and_best_blocks() {
	let (node, provider, chain) = serve(Node::new(3, 5));
	let events = block_on(chain.head_events(GENESIS)).unwrap();
	let received = collect_in_background(events, 4);
	announce(&node, &provider, finalized_event(&node, 4));
	announce(&node, &provider, best_event(&node, 4));

	let received = received.recv_timeout(TIMEOUT).expect("four head events");
	let node = node.lock().unwrap();
	let (finalized, best): (Vec<_>, Vec<_>) =
		received.into_iter().partition(|event| matches!(event, HeadEvent::Finalized(_)));

	assert_eq!(
		finalized,
		vec![HeadEvent::Finalized(node.block(3)), HeadEvent::Finalized(node.block(4))],
	);
	assert_eq!(best, vec![HeadEvent::Best(node.block(5)), HeadEvent::Best(node.block(4))]);
	assert_eq!(legacy_requests(&provider), no_requests());
}

#[test]
fn validate_reports_the_pool_verdict() {
	let (node, provider, chain) = serve(Node::new(3, 5));
	let valid = block_on(chain.validate(GENESIS, &extrinsic(1))).unwrap();
	node.lock().unwrap().validation = Validation::Invalid;
	let invalid = block_on(chain.validate(GENESIS, &extrinsic(1))).unwrap();

	assert!(valid.is_valid());
	assert_eq!(invalid, ValidationResult::Invalid(TransactionInvalid::Payment));
	assert_eq!(legacy_requests(&provider), no_requests());
}

#[test]
fn submit_and_watch_sends_the_bytes_once_and_ends_after_finalization() {
	let mut node = Node::new(3, 5);
	let (third, first, second) = (node.block(3).hash, node.block(4).hash, node.block(5).hash);
	node.follow_events = vec![
		json!({"event": "newBlock", "blockHash": first, "parentBlockHash": third, "newRuntime": null}),
		json!({"event": "newBlock", "blockHash": second, "parentBlockHash": first, "newRuntime": null}),
		json!({"event": "bestBlockChanged", "bestBlockHash": second}),
		json!({"event": "finalized", "finalizedBlockHashes": [first, second], "prunedBlockHashes": []}),
	];
	node.watch_events = vec![
		json!({"event": "bestChainBlockIncluded", "block": {"hash": first, "index": "0"}}),
		json!({"event": "bestChainBlockIncluded", "block": null}),
		json!({"event": "bestChainBlockIncluded", "block": {"hash": second, "index": "0"}}),
		json!({"event": "finalized", "block": {"hash": second, "index": "0"}}),
		json!({"event": "dropped", "error": "after finalization"}),
	];
	let (_, provider, chain) = serve(node);

	let events: Vec<WatchEvent> =
		block_on(block_on(chain.submit_and_watch(GENESIS, &extrinsic(1))).unwrap().collect());

	assert_eq!(
		events,
		vec![
			WatchEvent::InBestBlock(first),
			WatchEvent::NoLongerInBestBlock,
			WatchEvent::InBestBlock(second),
			WatchEvent::InFinalizedBlock(second),
		],
	);
	let submitted = format!("0x{}", hex::encode(extrinsic(1).bytes()));
	let sent = provider.sent.lock().unwrap().clone();
	assert_eq!(
		sent.iter()
			.filter(|request| request.contains("transactionWatch_v1_submitAndWatch"))
			.map(|request| request.contains(&submitted))
			.collect::<Vec<_>>(),
		vec![true],
	);
}

#[test]
fn submit_and_watch_ends_when_the_pool_rejects_the_extrinsic() {
	let mut node = Node::new(3, 5);
	node.watch_events = vec![json!({"event": "invalid", "error": "scripted invalid"})];
	let (_, _, chain) = serve(node);

	let events: Vec<WatchEvent> =
		block_on(block_on(chain.submit_and_watch(GENESIS, &extrinsic(1))).unwrap().collect());

	assert_eq!(events, vec![WatchEvent::Invalid("scripted invalid".into())]);
}

#[test]
fn reads_and_submission_share_one_metadata_download() {
	// The hub and the client that submits read one chain config, so the
	// metadata a hub read loads is the metadata submission uses.
	let mut node = Node::new(3, 5);
	let at = node.block(4);
	node.bodies.insert(at.hash, vec![extrinsic(1).bytes().to_vec()]);
	node.events.insert(at.hash, system_events(&[(0, "ExtrinsicSuccess")]));
	node.watch_events = vec![json!({"event": "invalid", "error": "scripted invalid"})];
	let (_, provider, chain) = serve(node);

	block_on(chain.dispatch_outcome(GENESIS, at, extrinsic(1).hash())).unwrap();
	let _: Vec<WatchEvent> =
		block_on(block_on(chain.submit_and_watch(GENESIS, &extrinsic(1))).unwrap().collect());

	assert_eq!(method_count(&provider, "Metadata_metadata_at_version"), 1);
}

#[test]
fn block_hash_is_an_error_when_the_node_cannot_serve_a_finalized_height() {
	// A light client answers null for every height it cannot verify. Taking
	// that as "no such block" would make every recorded inclusion look
	// reorged out.
	let mut node = Node::new(8, 9);
	node.unservable_heights.insert(2);
	let (_, _, chain) = serve(node);

	assert!(block_on(chain.block_hash(GENESIS, 2)).is_err());
}

#[test]
fn a_known_block_whose_body_the_node_cannot_serve_is_an_error() {
	// A pruned or light node knows the header but answers null for the body;
	// that does not prove the extrinsic is absent.
	let mut node = Node::new(3, 5);
	let at = node.block(4);
	node.unservable_bodies.insert(at.hash);
	let (_, _, chain) = serve(node);

	assert!(block_on(chain.extrinsic_hashes(GENESIS, at)).is_err());
	assert!(block_on(chain.dispatch_outcome(GENESIS, at, extrinsic(1).hash())).is_err());
}

#[test]
fn head_events_report_only_blocks_the_node_announced() {
	// Filling a finality gap by height asks for hashes a light client cannot
	// give; a null answer must never turn into the best block reported as
	// finalized.
	let mut node = Node::new(3, 7);
	node.unservable_heights.extend([4, 5]);
	let (node, provider, chain) = serve(node);
	let events = block_on(chain.head_events(GENESIS)).unwrap();
	let finalized_events = events
		.filter(|event| core::future::ready(matches!(event, Ok(HeadEvent::Finalized(_)))))
		.boxed();
	let received = collect_in_background(finalized_events, 2);
	announce(&node, &provider, finalized_event(&node, 6));

	let received = received.recv_timeout(TIMEOUT).expect("two finalized heads");

	let node = node.lock().unwrap();
	assert_eq!(
		received,
		vec![HeadEvent::Finalized(node.block(3)), HeadEvent::Finalized(node.block(6))],
	);
	assert_eq!(legacy_requests(&provider), no_requests());
}

#[test]
fn validate_checks_against_the_best_block() {
	// The pool validates at best; checking at finalized rejects extrinsics
	// whose mortality is anchored at an unfinalized best block.
	let mut node = Node::new(3, 5);
	node.validation = Validation::ValidOnlyAtBest;
	let (_, _, chain) = serve(node);

	assert!(block_on(chain.validate(GENESIS, &extrinsic(1))).unwrap().is_valid());
}

#[test]
fn a_closed_transport_is_unavailable_rather_than_a_node_failure() {
	// Callers retry an unavailable chain later but give up on a node that
	// answered; a dead connection is the former.
	let (_, provider, chain) = serve(Node::new(3, 5));
	provider.sender.lock().unwrap().take();

	let failure = block_on(chain.block_hash(GENESIS, 1)).unwrap_err();

	assert_eq!(failure.kind(), RuntimeFailureKind::Unavailable);
}

#[test]
fn submit_and_watch_ends_when_the_node_stops_tracking() {
	// A node that gives up on the watch reports it as an error; the extrinsic
	// may still land, so the stream ends and leaves the outcome to recovery.
	let mut node = Node::new(3, 5);
	node.watch_events = vec![json!({"event": "error", "error": "scripted error"})];
	let (_, _, chain) = serve(node);

	let events: Vec<WatchEvent> =
		block_on(block_on(chain.submit_and_watch(GENESIS, &extrinsic(1))).unwrap().collect());

	assert_eq!(events, vec![WatchEvent::Error("scripted error".into())]);
}

#[test]
fn head_events_need_no_runtime_metadata() {
	// Heads come numbered from the follow, so watching heads costs no
	// metadata download.
	let (node, provider, chain) = serve(Node::new(3, 5));
	let events = block_on(chain.head_events(GENESIS)).unwrap();
	let received = collect_in_background(events, 3);
	announce(&node, &provider, best_event(&node, 4));

	let received = received.recv_timeout(TIMEOUT).expect("three head events");

	assert!(received.contains(&HeadEvent::Best(node.lock().unwrap().block(4))), "{received:?}");
	assert_eq!(method_count(&provider, "Metadata_metadata_at_version"), 0);
}
