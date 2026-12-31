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
	TxSubmitter, TxValidator, WatchEvent, WatchedHead,
};
use crate::{
	Spawner,
	chain_runtime::{ChainRuntime, RuntimeFailureKind},
	host_internal::extrinsic::tests::{
		BULLETIN_METADATA_BYTES, bulletin_chain_state, runtime_call_serving_metadata, system_events,
	},
	test_support::{ScriptedProvider, notification_sender},
};

mod evm_contract_caller;
mod follow_hub;
mod live_extrinsic_builder;
mod live_storage_watch;

pub use live_storage_watch::{
	bundled_paseo_next_v2, live_asset_hub, live_asset_hub_genesis, live_chain, live_chains,
	tokio_spawner,
};
mod watched_storage;

const GENESIS: H256 = H256([0xab; 32]);
const STORAGE_SUBSCRIPTION: &str = "storage";
/// The storage key of `System.Events` on every Substrate chain.
const SYSTEM_EVENTS_KEY: &str =
	"0x26aa394eea5630e07c48ae0c9558cef780d41e5e16056765bc8461851072c9d7";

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
	/// The events the node sends on the watch of a submitted extrinsic.
	pub watch_events: Vec<Value>,
	/// Whether the node refuses a submission itself.
	pub refuses_submissions: bool,
	/// Subscription ids of the follows opened so far.
	follows: Vec<String>,
	/// Whether a follow opens without sending an event.
	silent_follows: bool,
	/// The `result` or `error` member `chainHead_v1_storage` answers with, in
	/// place of an operation that reads the keys.
	storage_answer: Option<Value>,
	/// Whether a `chainHead_v1_call` is started and never finished.
	unfinished_calls: bool,
	/// Whether a `chainHead_v1_stopOperation` goes unanswered.
	unanswered_stops: bool,
	/// How many blocks before the finalized one `initialized` also names.
	replayed_finalized: u64,
	next_operation: usize,
	/// The `RuntimeMetadataPrefixed` bytes the node serves, the bulletin
	/// fixture unless a test sets another.
	pub metadata: &'static [u8],
	/// What `AccountNonceApi_account_nonce` answers for every account.
	pub account_nonce: u32,
	/// What `chainSpec_v1_properties` answers.
	pub spec_properties: Value,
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
			refuses_submissions: false,
			follows: Vec::new(),
			silent_follows: false,
			storage_answer: None,
			unfinished_calls: false,
			unanswered_stops: false,
			replayed_finalized: 0,
			next_operation: 0,
			metadata: BULLETIN_METADATA_BYTES,
			account_nonce: 0,
			spec_properties: json!({}),
		}
	}

	/// Makes `state_queryStorageAt` answer `value` for `key` at every block.
	pub fn store_at_every_block(&mut self, key: Vec<u8>, value: Vec<u8>) {
		for header in &self.headers {
			let at = header_hash(header);
			self.storage.entry(at).or_default().insert(key.clone(), value.clone());
		}
	}

	/// Stores `entries` at block `number`, for storage reads at that block to
	/// answer.
	pub fn store_at_block(&mut self, number: u64, entries: Vec<(Vec<u8>, Vec<u8>)>) {
		let at = self.block(number).hash;
		self.storage.entry(at).or_default().extend(entries);
	}

	/// The hash of block `number`.
	pub fn block_hash(&self, number: u64) -> H256 {
		self.block(number).hash
	}

	fn block(&self, number: u64) -> HashAndNumber {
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

	fn runtime_call(&self, method: &str, at: &Value) -> Vec<u8> {
		if method == "AccountNonceApi_account_nonce" {
			return self.account_nonce.encode();
		}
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

	/// `event` as a frame on each follow opened so far.
	pub fn on_every_follow(&self, event: &Value) -> Vec<String> {
		self.follows.iter().map(|follow| follow_event(follow, event.clone())).collect()
	}

	/// The follow event making block `number` the new head of `kind`.
	fn head_event(&self, kind: WatchedHead, number: u64) -> Value {
		let hash = self.block(number).hash;
		match kind {
			WatchedHead::Best => json!({"event": "bestBlockChanged", "bestBlockHash": hash}),
			WatchedHead::Finalized => {
				json!({"event": "finalized", "finalizedBlockHashes": [hash], "prunedBlockHashes": []})
			},
		}
	}

	/// The frames announcing block `number` as the new head of `kind` on
	/// each follow opened so far.
	pub fn head_frames(&self, kind: WatchedHead, number: u64) -> Vec<String> {
		self.on_every_follow(&self.head_event(kind, number))
	}

	/// The frames of an operation started on the follow in `params`: the
	/// reply naming it, then `events` with its id filled in.
	fn operation(
		&mut self,
		response: &dyn Fn(Value) -> String,
		params: &Value,
		events: Vec<Value>,
	) -> Vec<String> {
		self.next_operation += 1;
		let operation_id = format!("operation-{}", self.next_operation);
		let mut frames = vec![response(json!({"result": "started", "operationId": operation_id}))];
		frames.extend(events.into_iter().map(|mut event| {
			event["operationId"] = json!(operation_id);
			follow_event(params[0].as_str().unwrap(), event)
		}));
		frames
	}

	/// The frames the node answers one JSON-RPC request frame with: the
	/// response, followed by the notifications it starts.
	pub fn respond(&mut self, request: &str) -> Vec<String> {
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
			"chainSpec_v1_properties" => vec![response(self.spec_properties.clone())],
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
			"chainHead_v1_follow" => {
				let follow = format!("follow-{}", self.follows.len() + 1);
				self.follows.push(follow.clone());
				if self.silent_follows {
					return vec![response(json!(follow))];
				}
				let mut frames = vec![
					response(json!(follow)),
					follow_event(&follow, json!({
						"event": "initialized",
						"finalizedBlockHashes": (self.finalized - self.replayed_finalized..=self.finalized)
							.map(|number| self.block(number).hash)
							.collect::<Vec<_>>(),
						"finalizedBlockRuntime": null
					})),
				];
				for number in self.finalized + 1..=self.best {
					frames.push(follow_event(&follow, json!({
						"event": "newBlock",
						"blockHash": self.block(number).hash,
						"parentBlockHash": self.block(number - 1).hash,
						"newRuntime": null
					})));
				}
				let best = self.block(self.best).hash;
				frames.push(follow_event(&follow, json!({"event": "bestBlockChanged", "bestBlockHash": best})));
				frames
			},
			"chainHead_v1_body" => {
				let hash = parse_hash(&params[1]).unwrap();
				let done = if self.unservable_bodies.contains(&hash) {
					json!({"event": "operationInaccessible"})
				} else {
					let body: Vec<String> = self
						.bodies
						.get(&hash)
						.into_iter()
						.flatten()
						.map(|extrinsic| format!("0x{}", hex::encode(extrinsic)))
						.collect();
					json!({"event": "operationBodyDone", "value": body})
				};
				self.operation(&response, params, vec![done])
			},
			"chainHead_v1_storage" if self.storage_answer.is_some() => {
				let mut answer = self.storage_answer.clone().unwrap();
				answer["jsonrpc"] = json!("2.0");
				answer["id"] = id.clone();
				vec![answer.to_string()]
			},
			"chainHead_v1_storage" => {
				let hash = parse_hash(&params[1]).unwrap();
				let items: Vec<Value> = params[2]
					.as_array()
					.unwrap()
					.iter()
					.filter_map(|item| {
						let key = hex::decode(item["key"].as_str()?.trim_start_matches("0x")).ok()?;
						let stored = self.storage.get(&hash).and_then(|stored| stored.get(&key));
						let events = || self.events.get(&hash).filter(|_| item["key"] == SYSTEM_EVENTS_KEY);
						let value = stored.or_else(events)?;
						Some(json!({"key": item["key"], "value": format!("0x{}", hex::encode(value))}))
					})
					.collect();
				let items = json!({"event": "operationStorageItems", "items": items});
				self.operation(&response, params, vec![items, json!({"event": "operationStorageDone"})])
			},
			"chainHead_v1_header" => {
				let header = self
					.header_at(&params[1])
					.map(|header| json!(format!("0x{}", hex::encode(header.encode()))));
				vec![response(header.unwrap_or(Value::Null))]
			},
			"chainHead_v1_call" if self.unfinished_calls => self.operation(&response, params, vec![]),
			"chainHead_v1_call" => {
				let output = self.runtime_call(params[2].as_str().unwrap(), &params[1]);
				let output = format!("0x{}", hex::encode(output));
				self.operation(&response, params, vec![json!({"event": "operationCallDone", "output": output})])
			},
			"transactionWatch_v1_submitAndWatch" if self.refuses_submissions => {
				let error = json!({"code": -32603, "message": "scripted send failure"});
				vec![json!({"jsonrpc": "2.0", "id": id, "error": error}).to_string()]
			},
			"transactionWatch_v1_submitAndWatch" => {
				let mut frames = vec![response(json!("tx-1"))];
				for event in &self.follow_events {
					frames.extend(self.on_every_follow(event));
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
			"chainHead_v1_stopOperation" if self.unanswered_stops => vec![],
			"state_unsubscribeStorage" |
			"chainHead_v1_unpin" |
			"chainHead_v1_unfollow" |
			"chainHead_v1_stopOperation" |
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

/// An extrinsic service over a scripted node serving `metadata`.
pub fn extrinsic_service_serving(metadata: &'static [u8]) -> super::ExtrinsicService {
	let mut node = Node::new(4, 6);
	node.metadata = metadata;
	extrinsic_service_over_node(node)
}

/// An extrinsic service over the scripted `node`.
pub fn extrinsic_service_over_node(node: Node) -> super::ExtrinsicService {
	let (_node, _provider, chain) = serve(node);
	super::ExtrinsicService::over_chain(chain)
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

const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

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
	let (node, _, chain) = serve(Node::new(3, 5));
	let expected = {
		let node = node.lock().unwrap();
		Heads { finalized: node.block(3), best: node.block(5) }
	};

	assert_eq!(block_on(chain.heads(GENESIS)).unwrap(), expected);
}

/// The core reads each stack chain's native token from these properties.
#[test]
fn spec_properties_are_the_ones_the_node_answers() {
	let properties = json!({ "tokenSymbol": "DOT", "tokenDecimals": 10 });
	let mut node = Node::new(0, 0);
	node.spec_properties = properties.clone();
	let (_, _, chain) = serve(node);

	assert_eq!(block_on(chain.spec_properties("test", GENESIS.as_bytes())).unwrap(), properties);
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

#[test]
fn block_number_is_read_from_the_header_and_none_for_an_unknown_block() {
	let (node, _, chain) = serve(Node::new(3, 5));
	let fourth = node.lock().unwrap().block(4).hash;

	assert_eq!(block_on(chain.block_number(GENESIS, fourth)).unwrap(), Some(4));
	assert_eq!(block_on(chain.block_number(GENESIS, H256([7; 32]))).unwrap(), None);
}

#[test]
fn extrinsic_hashes_follow_block_order_and_are_none_for_an_unknown_block() {
	let mut node = Node::new(3, 5);
	let at = node.block(2).hash;
	node.bodies
		.insert(at, vec![extrinsic(1).bytes().to_vec(), extrinsic(2).bytes().to_vec()]);
	let (_, _, chain) = serve(node);

	assert_eq!(
		block_on(chain.extrinsic_hashes(GENESIS, at)).unwrap(),
		Some(vec![extrinsic(1).hash(), extrinsic(2).hash()]),
	);
	assert_eq!(block_on(chain.extrinsic_hashes(GENESIS, H256([7; 32]))).unwrap(), None);
}

#[test]
fn dispatch_outcome_reads_the_events_of_that_extrinsics_index() {
	// Events of every extrinsic share one storage value; reading another
	// extrinsic's event would report the wrong outcome.
	let mut node = Node::new(3, 5);
	let at = node.block(2);
	node.bodies
		.insert(at.hash, vec![extrinsic(1).bytes().to_vec(), extrinsic(2).bytes().to_vec()]);
	node.events
		.insert(at.hash, system_events(&[(0, "ExtrinsicSuccess"), (1, "ExtrinsicFailed")]));
	let (_, _, chain) = serve(node);

	let outcomes = [extrinsic(1), extrinsic(2), extrinsic(3)]
		.map(|extrinsic| block_on(chain.dispatch_outcome(GENESIS, at, extrinsic.hash())).unwrap());

	let failed = DispatchOutcome::Failed("Some unknown error occurred.".to_string());
	assert_eq!(outcomes, [Some(DispatchOutcome::Succeeded), Some(failed), None],);
}

#[test]
fn dispatch_outcome_without_a_dispatch_event_is_an_error() {
	// An included extrinsic always emits ExtrinsicSuccess or ExtrinsicFailed.
	// Missing both means the events can't be trusted, not that it failed.
	let mut node = Node::new(3, 5);
	let at = node.block(2);
	node.bodies.insert(at.hash, vec![extrinsic(1).bytes().to_vec()]);
	let (_, _, chain) = serve(node);

	assert!(block_on(chain.dispatch_outcome(GENESIS, at, extrinsic(1).hash())).is_err());
}

#[test]
fn head_events_report_the_current_heads_and_then_each_new_one() {
	let (node, provider, chain) = serve(Node::new(3, 5));
	let events = block_on(chain.head_events(GENESIS)).unwrap();
	let received = collect_in_background(events, 4);
	let heads = [WatchedHead::Best, WatchedHead::Finalized];
	for frame in heads.into_iter().flat_map(|kind| node.lock().unwrap().head_frames(kind, 4)) {
		notification_sender(&provider).unbounded_send(frame).unwrap();
	}

	let mut received = received.recv_timeout(TIMEOUT).expect("four head events");
	received.sort_by_key(|event| matches!(event, HeadEvent::Best(_)));
	let node = node.lock().unwrap();

	assert_eq!(
		received,
		vec![
			HeadEvent::Finalized(node.block(3)),
			HeadEvent::Finalized(node.block(4)),
			HeadEvent::Best(node.block(5)),
			HeadEvent::Best(node.block(4)),
		],
	);
}

#[test]
fn validate_reports_the_pool_verdict() {
	let (node, _, chain) = serve(Node::new(3, 5));
	let valid = block_on(chain.validate(GENESIS, &extrinsic(1))).unwrap();
	node.lock().unwrap().validation = Validation::Invalid;
	let invalid = block_on(chain.validate(GENESIS, &extrinsic(1))).unwrap();

	assert!(valid.is_valid());
	assert_eq!(invalid, ValidationResult::Invalid(TransactionInvalid::Payment));
}

#[test]
fn submit_and_watch_sends_the_bytes_once_and_ends_after_finalization() {
	let mut node = Node::new(3, 5);
	let (first, second) = (node.block(4).hash, node.block(5).hash);
	node.follow_events = vec![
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
	// Both subxt clients are built from one chain config, so the metadata the
	// legacy reads load is the metadata submission uses.
	let mut node = Node::new(3, 5);
	let at = node.block(2);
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
	let at = node.block(2);
	node.unservable_bodies.insert(at.hash);
	let (_, _, chain) = serve(node);

	assert!(block_on(chain.extrinsic_hashes(GENESIS, at.hash)).is_err());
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
	let received = collect_in_background(events, 3);
	for frame in node.lock().unwrap().head_frames(WatchedHead::Finalized, 6) {
		notification_sender(&provider).unbounded_send(frame).unwrap();
	}

	let mut received = received.recv_timeout(TIMEOUT).expect("three head events");
	received.retain(|event| matches!(event, HeadEvent::Finalized(_)));
	let node = node.lock().unwrap();

	assert_eq!(
		received,
		vec![HeadEvent::Finalized(node.block(3)), HeadEvent::Finalized(node.block(6))]
	);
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
	// The hub numbers blocks from their headers, so watching heads costs no
	// metadata download.
	let (node, provider, chain) = serve(Node::new(3, 5));
	let events = block_on(chain.head_events(GENESIS)).unwrap();

	let received = collect_in_background(events, 2).recv_timeout(TIMEOUT).expect("two heads");

	assert!(received.contains(&HeadEvent::Best(node.lock().unwrap().block(5))));
	assert_eq!(method_count(&provider, "Metadata_metadata_at_version"), 0);
}
