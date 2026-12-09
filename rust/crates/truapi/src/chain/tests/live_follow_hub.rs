//! The follow hub's reads against live paseo-next-v2 chains, checked against
//! plain legacy reads of the same blocks on a second connection. Ignored by
//! default; run with
//! `cargo test -p truapi --lib chain::tests::live_follow_hub -- --ignored --nocapture
//! --test-threads=1`.
//!
//! Every frame the runtime under test sends is recorded per connection, so
//! each check also states which JSON-RPC methods its reads used. Nothing is
//! submitted.
//!
//! The `full_node_*` tests reach one chain over WebSocket, and the
//! `light_client_*` test reaches it on the light client from the bundled
//! paseo-next-v2 stack. `LIVE_FOLLOW_HUB_CHAIN` picks the chain: `asset-hub`
//! (the default), `people` or `bulletin`. `LIVE_FOLLOW_HUB_CHECKS` names the
//! checks the two tests that run every check make, comma separated: `heads`,
//! `blocks`, `validation`, `nonces`, `held`, `old`, `recovery`,
//! `two-follows`, and the opt-in `repeated-bodies`, `subxt-after-close` and
//! `subxt-after-close-with-hub`.

use core::time::Duration;
use std::{
	collections::{BTreeMap, HashMap, HashSet, VecDeque},
	sync::{
		Arc, Mutex,
		atomic::{AtomicBool, AtomicU64, Ordering},
	},
	time::Instant,
};

use futures::{
	StreamExt,
	channel::oneshot,
	stream::{BoxStream, FuturesUnordered},
};
use parity_scale_codec::{Compact, Decode, Encode};
use serde_json::{Value, json};
use sp_crypto_hashing::blake2_256;
use subxt::{
	config::substrate::SubstrateHeader,
	tx::{TransactionInvalid, TransactionUnknown, TransactionValid, ValidationResult},
	utils::{AccountId32, H256},
};
use truapi_provider::{ChainSource, EmbeddedChainProvider, LightStack, platform::ChainProvider};

use super::{FixedExtensionVersions, bundled_paseo_next_v2};
use crate::{
	Spawner,
	chain::{
		AccountNonces, BlockBackend, ChainHeads, DispatchOutcome, EncodedExtrinsic,
		ExtrinsicService, HashAndNumber, HeadEvent, Heads, TxValidator, WatchedHead,
	},
	chain_runtime::{
		At, AtHeight, ChainRuntime, FollowHub, HostChainProvider, HubError, RuntimeChainProvider,
		RuntimeFailure, system_events_key,
	},
	host_internal::{bulletin::build_signed_store_transaction, extrinsic::Sr25519Signer},
	host_logic::dotns_gateway::{AsDotnsGatewayExtension, Link, RegisterNameCallArgs},
	platform::{ChainExtensionVersion, ExtensionVersionMap, JsonRpcConnection},
};

const VALIDATE_TRANSACTION: &str = "TaggedTransactionQueue_validate_transaction";

/// The most follows one connection may hold open: the hub's and Subxt's.
const MOST_FOLLOWS: usize = 2;

/// Longest wait for one head: a parachain can take several relay blocks to
/// finalize one.
const HEAD_WAIT: Duration = Duration::from_mins(3);

/// Longest wait for the light client to sync and the follow to initialize.
const READY_WAIT: Duration = Duration::from_mins(8);

/// A paseo-next-v2 chain: its node and the genesis the host configures.
#[derive(Clone, Copy)]
struct LiveChain {
	name: &'static str,
	ws: &'static str,
	genesis: &'static str,
}

const PEOPLE: LiveChain = LiveChain {
	name: "people",
	ws: "wss://paseo-people-next-system-rpc.polkadot.io",
	genesis: "4a2b5b737de1da59e209b0000a876ec2fa20035dc34fd292a848da32d255ad48",
};
const ASSET_HUB: LiveChain = LiveChain {
	name: "asset-hub",
	ws: "wss://paseo-asset-hub-next-rpc.polkadot.io",
	genesis: "4349b00e54897e21196fd331015fc5be0f14e118beb0375ed2bb1793737bb57a",
};
const BULLETIN: LiveChain = LiveChain {
	name: "bulletin",
	ws: "wss://paseo-bulletin-next-rpc.polkadot.io",
	genesis: "8cfe6717dc4becfda2e13c488a1e2061ff2dfee96e7d031157f72d36716c0a22",
};

impl LiveChain {
	/// The chain `LIVE_FOLLOW_HUB_CHAIN` names, Asset Hub by default.
	fn chosen() -> Self {
		match std::env::var("LIVE_FOLLOW_HUB_CHAIN").as_deref() {
			Ok("people") => PEOPLE,
			Ok("bulletin") => BULLETIN,
			Ok("asset-hub") | Err(_) => ASSET_HUB,
			Ok(other) => panic!("unknown LIVE_FOLLOW_HUB_CHAIN {other}"),
		}
	}

	fn genesis(&self) -> H256 {
		H256::from_slice(&hex::decode(self.genesis).expect("genesis is hex"))
	}

	/// A provider over this chain's full node alone.
	fn full_node(&self) -> EmbeddedChainProvider {
		let source = ChainSource::rpc_node(self.ws.parse().expect("a WebSocket URL"));
		EmbeddedChainProvider::builder().chain(self.genesis().0, source).build()
	}
}

/// A provider serving the paseo-next-v2 stack on the light client, from the
/// descriptor and light specs the repository bundles.
fn light_client() -> EmbeddedChainProvider {
	let specs: BTreeMap<String, String> = serde_json::from_str(include_str!(
		"../../../../../../stacks/light-specs/paseo-next-v2.json"
	))
	.expect("the bundled light specs parse");
	let stack = LightStack::new("paseo-next-v2", &bundled_paseo_next_v2()).expect("a valid stack");
	for source in stack.light_specs() {
		let Some(spec) = specs.get(&source.sha256) else { continue };
		stack
			.add_light_spec(source.genesis_hash, spec.as_bytes())
			.expect("the spec matches");
	}
	EmbeddedChainProvider::builder().stack(stack).build()
}

/// Whether `method` is outside the new JSON-RPC API.
fn is_legacy(method: &str) -> bool {
	!["chainHead_v1_", "chainSpec_v1_", "transaction_v1_", "transactionWatch_v1_", "rpc_methods"]
		.iter()
		.any(|prefix| method.starts_with(prefix))
}

/// Requests sent, by method.
type Tally = BTreeMap<String, usize>;

/// What one connection of the runtime under test sent.
#[derive(Default)]
struct Frames {
	sent: Tally,
	/// Ids of follow requests the node has not answered.
	pending_follows: HashSet<String>,
	/// Follows the node opened and neither side has ended.
	open_follows: HashSet<String>,
	/// The most follows open or being opened at once.
	most_follows: usize,
	follows_opened: usize,
	stops: usize,
	/// Requests the node has not answered, by id: the method, the follow it
	/// names and when it was sent.
	unanswered: HashMap<String, (String, String, Instant)>,
	/// Operations the node started and has not ended, by follow and
	/// operation id: the method and when it started.
	operations: HashMap<String, (String, Instant)>,
	/// The newest frames either way, cut short, for a failure report.
	newest: VecDeque<String>,
}

impl Frames {
	/// Keeps `frame` among the newest, cut to its first characters. Block
	/// announcements and unpins are left out, since they would crowd out the
	/// requests a failure report is about.
	fn keep(&mut self, direction: &str, frame: &str) {
		const ROUTINE: [&str; 5] = [
			r#""event":"newBlock""#,
			r#""event":"bestBlockChanged""#,
			r#""event":"finalized""#,
			"chainHead_v1_unpin",
			r#""result":null"#,
		];
		if ROUTINE.iter().any(|routine| frame.contains(routine)) {
			return;
		}
		let start: String = frame.chars().take(260).collect();
		self.newest.push_back(format!("{direction} {start}"));
		if self.newest.len() > 80 {
			self.newest.pop_front();
		}
	}

	fn sent(&mut self, frame: &str) {
		self.keep("sent", frame);
		let Ok(frame) = serde_json::from_str::<Value>(frame) else { return };
		let Some(method) = frame["method"].as_str() else { return };
		*self.sent.entry(method.to_string()).or_default() += 1;
		let follow = frame["params"][0].as_str().unwrap_or_default();
		let request = (method.to_string(), follow.to_string(), Instant::now());
		self.unanswered.insert(frame["id"].to_string(), request);
		match method {
			"chainHead_v1_follow" => {
				self.pending_follows.insert(frame["id"].to_string());
			},
			"chainHead_v1_unfollow" => {
				self.open_follows.remove(follow);
			},
			"chainHead_v1_stopOperation" => {
				let operation = frame["params"][1].as_str().unwrap_or_default();
				self.operations.remove(&format!("{follow}/{operation}"));
			},
			_ => {},
		}
		self.count_follows();
	}

	fn received(&mut self, frame: &str) {
		self.keep("got ", frame);
		let Ok(frame) = serde_json::from_str::<Value>(frame) else { return };
		if !frame["id"].is_null() {
			let id = frame["id"].to_string();
			if self.pending_follows.remove(&id) &&
				let Some(follow) = frame["result"].as_str()
			{
				self.open_follows.insert(follow.to_string());
				self.follows_opened += 1;
			}
			if let Some((method, follow, _)) = self.unanswered.remove(&id) &&
				let Some(operation) = frame["result"]["operationId"].as_str()
			{
				self.operations
					.insert(format!("{follow}/{operation}"), (method, Instant::now()));
			}
		}
		if frame["method"] == "chainHead_v1_followEvent" {
			let follow = frame["params"]["subscription"].as_str().unwrap_or_default();
			let event = &frame["params"]["result"];
			match event["event"].as_str().unwrap_or_default() {
				"stop" => {
					self.stops += 1;
					self.open_follows.remove(follow);
				},
				"operationBodyDone" |
				"operationCallDone" |
				"operationStorageDone" |
				"operationError" |
				"operationInaccessible" => {
					let operation = event["operationId"].as_str().unwrap_or_default();
					self.operations.remove(&format!("{follow}/{operation}"));
				},
				_ => {},
			}
		}
		self.count_follows();
	}

	/// The requests and the operations the node has left open for over five
	/// seconds.
	fn overdue(&self) -> Vec<String> {
		let old = |since: &Instant| since.elapsed() > Duration::from_secs(5);
		let requests = self.unanswered.iter().filter(|(_, (_, _, sent))| old(sent)).map(
			|(id, (method, follow, sent))| {
				format!("request {id} {method} on {follow:?} unanswered for {:?}", sent.elapsed())
			},
		);
		let operations = self.operations.iter().filter(|(_, (_, started))| old(started)).map(
			|(operation, (method, started))| {
				format!("operation {operation} of {method} open for {:?}", started.elapsed())
			},
		);
		requests.chain(operations).collect()
	}

	fn count_follows(&mut self) {
		let open = self.pending_follows.len() + self.open_follows.len();
		self.most_follows = self.most_follows.max(open);
	}
}

/// A connection that records what is sent over it.
struct RecordedConnection {
	inner: Arc<dyn JsonRpcConnection>,
	frames: Arc<Mutex<Frames>>,
}

impl JsonRpcConnection for RecordedConnection {
	fn send(&self, request: String) {
		self.frames.lock().unwrap().sent(&request);
		self.inner.send(request);
	}

	fn responses(&self) -> BoxStream<'static, String> {
		let frames = self.frames.clone();
		self.inner
			.responses()
			.inspect(move |frame| frames.lock().unwrap().received(frame))
			.boxed()
	}

	fn mid_message_silence(&self) -> Option<Duration> {
		self.inner.mid_message_silence()
	}

	fn close(&self) {
		self.inner.close();
	}
}

/// A connection under the runtime, and what was sent over it.
type Recorded = (Arc<dyn JsonRpcConnection>, Arc<Mutex<Frames>>);

/// Every connection the runtime under test opened, in order.
#[derive(Default)]
struct Recorder {
	connections: Mutex<Vec<Recorded>>,
}

impl Recorder {
	/// Requests sent so far over every connection.
	fn tally(&self) -> Tally {
		let mut tally = Tally::new();
		for (_, frames) in self.connections.lock().unwrap().iter() {
			for (method, count) in &frames.lock().unwrap().sent {
				*tally.entry(method.clone()).or_default() += count;
			}
		}
		tally
	}

	/// Requests sent since `mark`.
	fn since(&self, mark: &Tally) -> Tally {
		let mut tally = self.tally();
		for (method, count) in mark {
			if let Some(now) = tally.get_mut(method) {
				*now -= count;
			}
		}
		tally.retain(|_, count| *count > 0);
		tally
	}

	fn connection_count(&self) -> usize {
		self.connections.lock().unwrap().len()
	}

	/// Prints what each connection sent and checks none held more than
	/// [`MOST_FOLLOWS`] follows open.
	fn report(&self, what: &str) {
		for (index, (_, frames)) in self.connections.lock().unwrap().iter().enumerate() {
			let frames = frames.lock().unwrap();
			println!(
				"[{what}] connection {index}: most follows open {}, follows opened {}, stops {}, sent {:?}",
				frames.most_follows, frames.follows_opened, frames.stops, frames.sent
			);
			let overdue = frames.overdue();
			if !overdue.is_empty() {
				println!("[{what}] connection {index} left open by the node: {overdue:#?}");
			}
			assert!(
				frames.most_follows <= MOST_FOLLOWS,
				"[{what}] connection {index} held {} follows open",
				frames.most_follows
			);
		}
	}

	/// Closes every connection under the runtime, as a dropped socket does.
	fn close_all(&self) {
		for (connection, _) in self.connections.lock().unwrap().iter() {
			connection.close();
		}
	}
}

/// The provider under the runtime, recording every connection it opens.
struct RecordingProvider {
	inner: HostChainProvider,
	recorder: Arc<Recorder>,
}

#[async_trait::async_trait]
impl RuntimeChainProvider for RecordingProvider {
	async fn connect(
		&self,
		genesis_hash: Vec<u8>,
	) -> Result<Arc<dyn JsonRpcConnection>, RuntimeFailure> {
		let inner = self.inner.connect(genesis_hash).await?;
		let frames = Arc::new(Mutex::new(Frames::default()));
		self.recorder.connections.lock().unwrap().push((inner.clone(), frames.clone()));
		Ok(Arc::new(RecordedConnection { inner, frames }))
	}
}

/// A block as the legacy methods serve it.
struct PlainBlock {
	number: u64,
	/// The hash of the header's encoding.
	header_hash: H256,
	/// Each extrinsic as `chain_getBlock` gives it.
	body: Vec<Vec<u8>>,
}

/// Calls awaiting their answer, by request id.
type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;

/// One connection of a [`PlainNode`], its answers routed by a reader task.
struct PlainLink {
	connection: Box<dyn JsonRpcConnection>,
	waiting: Waiting,
	/// Set once a call on it failed, so the next call connects again.
	failed: AtomicBool,
}

/// A second connection to the chain's full node that speaks only legacy
/// methods, for the reads the hub's answers are compared with.
struct PlainNode {
	chain: LiveChain,
	link: futures::lock::Mutex<Option<Arc<PlainLink>>>,
	next_id: AtomicU64,
	/// Calls sent again after a network failure.
	network_retries: AtomicU64,
}

impl PlainNode {
	fn new(chain: LiveChain) -> Self {
		Self {
			chain,
			link: futures::lock::Mutex::new(None),
			next_id: AtomicU64::new(1),
			network_retries: AtomicU64::new(0),
		}
	}

	/// The node's answer to one call, or the JSON-RPC error it gave. A
	/// network failure is retried on a new connection.
	async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
		for attempt in 1..=5 {
			match self.attempt(method, &params).await {
				Ok(answer) => return answer,
				Err(network) => {
					println!("network failure on plain {method}, attempt {attempt}: {network}");
					self.network_retries.fetch_add(1, Ordering::Relaxed);
					tokio::time::sleep(Duration::from_secs(2)).await;
				},
			}
		}
		panic!("network: the plain node did not answer {method} in 5 attempts");
	}

	/// The connection calls go over, opened again after a failure.
	async fn link(&self) -> Result<Arc<PlainLink>, String> {
		let mut link = self.link.lock().await;
		if let Some(link) = link.as_ref().filter(|link| !link.failed.load(Ordering::Relaxed)) {
			return Ok(link.clone());
		}
		let provider = self.chain.full_node();
		let connection = provider
			.connect(self.chain.genesis().0)
			.await
			.map_err(|error| format!("connect: {error:?}"))?;
		let waiting = Waiting::default();
		let (mut responses, answers) = (connection.responses(), waiting.clone());
		tokio::spawn(async move {
			while let Some(frame) = responses.next().await {
				let Ok(frame) = serde_json::from_str::<Value>(&frame) else { continue };
				let Some(id) = frame["id"].as_u64() else { continue };
				if let Some(answer) = answers.lock().unwrap().remove(&id) {
					let _ = answer.send(frame);
				}
			}
			// Dropping the senders fails every call still waiting.
			answers.lock().unwrap().clear();
		});
		let opened = Arc::new(PlainLink { connection, waiting, failed: AtomicBool::new(false) });
		*link = Some(opened.clone());
		Ok(opened)
	}

	/// One send and its answer. The outer error is a network failure.
	async fn attempt(&self, method: &str, params: &Value) -> Result<Result<Value, String>, String> {
		let link = self.link().await?;
		let id = self.next_id.fetch_add(1, Ordering::Relaxed);
		let (answer, answered) = oneshot::channel();
		link.waiting.lock().unwrap().insert(id, answer);
		let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
		link.connection.send(request.to_string());
		let answer = match tokio::time::timeout(Duration::from_secs(30), answered).await {
			Ok(Ok(answer)) => answer,
			failed => {
				link.failed.store(true, Ordering::Relaxed);
				link.waiting.lock().unwrap().remove(&id);
				let reason =
					if failed.is_err() { "no answer in 30 s" } else { "the connection closed" };
				return Err(reason.to_string());
			},
		};
		if !answer["error"].is_null() {
			return Ok(Err(answer["error"].to_string()));
		}
		Ok(Ok(answer["result"].clone()))
	}

	async fn must(&self, method: &str, params: Value) -> Value {
		self.call(method, params)
			.await
			.unwrap_or_else(|error| panic!("plain {method} failed: {error}"))
	}

	async fn finalized(&self) -> H256 {
		h256(&self.must("chain_getFinalizedHead", json!([])).await)
	}

	/// The hash of the block at `number` on the node's best chain.
	async fn hash_at(&self, number: u64) -> Option<H256> {
		let hash = self.must("chain_getBlockHash", json!([number])).await;
		(!hash.is_null()).then(|| h256(&hash))
	}

	/// The block `hash` from one `chain_getBlock`, `None` when the node does
	/// not know it.
	async fn block(&self, hash: H256) -> Option<PlainBlock> {
		let block = self.must("chain_getBlock", json!([hex0x(hash.as_bytes())])).await;
		if block.is_null() {
			return None;
		}
		let header: SubstrateHeader<H256> =
			serde_json::from_value(block["block"]["header"].clone()).expect("a header");
		let body = block["block"]["extrinsics"]
			.as_array()
			.expect("extrinsics")
			.iter()
			.map(bytes)
			.collect();
		Some(PlainBlock {
			number: header.number,
			header_hash: H256(blake2_256(&header.encode())),
			body,
		})
	}

	/// `System.Events` at `hash` from one `state_getStorage`, empty when
	/// absent.
	async fn events(&self, hash: H256) -> Vec<u8> {
		let key = hex0x(&system_events_key());
		let events = self.must("state_getStorage", json!([key, hex0x(hash.as_bytes())])).await;
		if events.is_null() { Vec::new() } else { bytes(&events) }
	}

	async fn next_index(&self, account: &AccountId32) -> u64 {
		let index = self.must("system_accountNextIndex", json!([account.to_string()])).await;
		index.as_u64().expect("a nonce")
	}

	async fn state_call(
		&self,
		function: &str,
		arguments: &[u8],
		at: H256,
	) -> Result<Vec<u8>, String> {
		let params = json!([function, hex0x(arguments), hex0x(at.as_bytes())]);
		self.call("state_call", params).await.map(|output| bytes(&output))
	}
}

fn hex0x(bytes: &[u8]) -> String {
	format!("0x{}", hex::encode(bytes))
}

fn bytes(value: &Value) -> Vec<u8> {
	let text = value.as_str().expect("a hex string");
	hex::decode(text.trim_start_matches("0x")).expect("hex")
}

fn h256(value: &Value) -> H256 {
	H256::from_slice(&bytes(value))
}

fn short(hash: H256) -> String {
	hex0x(&hash.as_bytes()[..6])
}

/// The hash of each extrinsic of `body`, as the core hashes them.
fn hashes(body: &[Vec<u8>]) -> Vec<H256> {
	body.iter().map(|extrinsic| H256(blake2_256(extrinsic))).collect()
}

/// How the runtime under test reaches the chain.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Access {
	FullNode,
	LightClient,
}

/// A runtime under test with its frames recorded, and the plain node its
/// answers are compared with.
struct Rig {
	access: Access,
	live: LiveChain,
	genesis: H256,
	chain: ChainRuntime,
	recorder: Arc<Recorder>,
	plain: PlainNode,
}

impl Rig {
	fn new(access: Access, live: LiveChain) -> Self {
		let provider = match access {
			Access::FullNode => live.full_node(),
			Access::LightClient => light_client(),
		};
		let recorder = Arc::new(Recorder::default());
		let provider = RecordingProvider {
			inner: HostChainProvider::new(Arc::new(provider)),
			recorder: recorder.clone(),
		};
		let spawner = Spawner::new(tokio::runtime::Handle::current());
		let chain = ChainRuntime::new(Arc::new(provider), spawner);
		println!("== {} over {access:?} ==", live.name);
		Self { access, live, genesis: live.genesis(), chain, recorder, plain: PlainNode::new(live) }
	}

	fn hub(&self) -> FollowHub {
		self.chain.follow_hub(self.genesis).expect("the core scope has a hub")
	}

	/// The hub's heads, once its follow has initialized. The light client
	/// syncs first, which outlasts the hub's own deadline.
	async fn ready(&self) -> Heads {
		let started = Instant::now();
		let mut failures = 0;
		loop {
			match self.chain.heads(self.genesis).await {
				Ok(heads) => {
					println!(
						"follow ready after {:?} and {failures} failed waits: finalized {} best {}",
						started.elapsed(),
						heads.finalized.number,
						heads.best.number
					);
					return heads;
				},
				Err(failure) => {
					failures += 1;
					println!("heads not ready after {:?}: {failure:?}", started.elapsed());
					assert!(started.elapsed() < READY_WAIT, "the follow never initialized");
					tokio::time::sleep(Duration::from_secs(1)).await;
				},
			}
		}
	}

	/// Checks nothing sent since `mark` is a legacy method, and prints what
	/// was sent.
	fn hub_only(&self, what: &str, mark: &Tally) {
		let sent = self.recorder.since(mark);
		println!("[{what}] sent: {sent:?}");
		let legacy: Vec<_> = sent.keys().filter(|method| is_legacy(method)).collect();
		assert!(legacy.is_empty(), "[{what}] sent legacy methods {legacy:?}");
		self.recorder.report(what);
		let retries = self.plain.network_retries.load(Ordering::Relaxed);
		println!("[{what}] plain node calls retried after a network failure: {retries}");
	}

	/// Fails the test over a `step` that never answered, with what was sent
	/// since `mark`.
	fn stuck(&self, step: &str, mark: &Tally) -> ! {
		self.recorder.report(step);
		if let Some((_, frames)) = self.recorder.connections.lock().unwrap().last() {
			println!("[{step}] newest frames: {:#?}", frames.lock().unwrap().newest);
		}
		panic!("{step} did not answer in 90 s, having sent {:?}", self.recorder.since(mark));
	}

	/// The plain node's block `hash`, waited for when it trails the light
	/// client.
	async fn plain_block(&self, hash: H256) -> PlainBlock {
		for _ in 0..30 {
			if let Some(block) = self.plain.block(hash).await {
				return block;
			}
			tokio::time::sleep(Duration::from_secs(2)).await;
		}
		panic!("the plain node never served block {hash:?}");
	}
}

async fn next_head(heads: &mut BoxStream<'static, HashAndNumber>) -> HashAndNumber {
	tokio::time::timeout(HEAD_WAIT, heads.next())
		.await
		.expect("a head in time")
		.expect("the head stream stays open")
}

/// What one lease read of a block.
struct HubBlock {
	block: HashAndNumber,
	body: Vec<Vec<u8>>,
	events: Vec<u8>,
}

/// The body and `System.Events` of `at`, read on one lease.
async fn hub_block(hub: &FollowHub, at: HashAndNumber) -> Result<HubBlock, String> {
	hub.run(At::Block(at), |lease| async move {
		let body = lease.body().await?;
		let events = lease.storage(vec![system_events_key()]).await?.pop().flatten();
		Ok::<_, HubError>(HubBlock {
			block: lease.block(),
			body,
			events: events.unwrap_or_default(),
		})
	})
	.await
	.map_err(|error| format!("{error:?}"))
}

/// How each read `dispatch_outcome` makes on a lease of `at` ends, for a
/// failure report.
async fn dispatch_parts(hub: &FollowHub, at: HashAndNumber) -> String {
	let parts = hub
		.run(At::Block(at), |lease| async move {
			let started = Instant::now();
			let body = lease.body().await.map(|body| body.len());
			let events = lease.storage(vec![system_events_key()]).await.map(|values| values.len());
			let metadata = lease.metadata().await.map(|_| "metadata");
			Ok::<_, HubError>(format!(
				"spec {:?}, body {body:?}, events {events:?}, metadata {metadata:?}, in {:?}",
				lease.spec_version(),
				started.elapsed()
			))
		})
		.await;
	format!("{parts:?}")
}

/// Repeated body reads: reads the body of each of three finalized blocks six
/// times in a row and prints how each read ended. It asserts nothing, since
/// what a light client's peers serve is not the hub's to decide.
async fn check_repeated_bodies(rig: &Rig) {
	rig.ready().await;
	let hub = rig.hub();
	let mut finalized = hub.heads(WatchedHead::Finalized);
	for _ in 0..3 {
		let head = next_head(&mut finalized).await;
		let reads = hub
			.run(At::Block(head), |lease| async move {
				let mut reads = Vec::new();
				for _ in 0..6 {
					let started = Instant::now();
					let read = lease.body().await.map(|body| body.len());
					reads.push(format!("{read:?} in {:?}", started.elapsed()));
				}
				Ok::<_, HubError>(reads)
			})
			.await;
		println!("six body reads of {} {}: {reads:?}", head.number, short(head.hash));
	}
	// Whether one read of each later block is served again, and how soon.
	let started = Instant::now();
	while started.elapsed() < Duration::from_mins(3) {
		let head = rig.chain.finalized_block(rig.genesis).await.expect("finalized block");
		let read = hub_block(&hub, head).await.map(|block| block.body.len());
		println!("one read of {} {:?} after the repeats: {read:?}", head.number, started.elapsed());
		tokio::time::sleep(Duration::from_secs(15)).await;
	}
	rig.recorder.report("repeated bodies");
}

/// Subxt's client after a close: closes the connection six times and times
/// Subxt's client reading its current block on each new one. With `with_hub`
/// the hub follows on each connection first. It asserts nothing: it tells a
/// client the hub leaves stuck from one stuck without it.
async fn check_subxt_after_close(rig: &Rig, with_hub: bool) {
	for round in 0..6 {
		if with_hub {
			rig.ready().await;
		}
		let mark = rig.recorder.tally();
		let started = Instant::now();
		let read = tokio::time::timeout(Duration::from_secs(90), async {
			let client = rig.chain.online_client(rig.genesis.as_bytes()).await.expect("a client");
			client.at_current_block().await.expect("a block").block_number()
		})
		.await;
		println!(
			"round {round}, hub {with_hub}: Subxt's current block {read:?} in {:?}, sent {:?}",
			started.elapsed(),
			rig.recorder.since(&mark)
		);
		rig.recorder.close_all();
		tokio::time::sleep(Duration::from_secs(2)).await;
	}
}

/// Heads: `current` and the stream report finalized and best blocks that
/// advance, best never below finalized, each finalized block canonical on
/// the plain node.
async fn check_heads(rig: &Rig) {
	let first = rig.ready().await;
	let mark = rig.recorder.tally();
	let mut events = rig.chain.head_events(rig.genesis).await.expect("head events open");

	let (mut finalized, mut best) = (Vec::<HashAndNumber>::new(), Vec::<HashAndNumber>::new());
	let mut stream_inversions = 0;
	let deadline = Instant::now() + HEAD_WAIT * 2;
	while finalized.len() < 5 || best.len() < 5 {
		let event = tokio::time::timeout_at(deadline.into(), events.next())
			.await
			.expect("heads keep arriving")
			.expect("the stream stays open")
			.expect("a head event");
		match event {
			HeadEvent::Finalized(head) => {
				if let Some(last) = finalized.last() {
					assert!(head.number > last.number, "finalized went from {last:?} to {head:?}");
				}
				finalized.push(head);
			},
			HeadEvent::Best(head) => best.push(head),
		}
		// The two kinds arrive on separate channels, so their order in the
		// merged stream is counted, not asserted.
		if let (Some(finalized), Some(best)) = (finalized.last(), best.last()) &&
			best.number < finalized.number
		{
			stream_inversions += 1;
		}
		let now = rig.chain.heads(rig.genesis).await.expect("current heads");
		assert!(now.best.number >= now.finalized.number, "best below finalized: {now:?}");
		let alone = rig.chain.finalized_block(rig.genesis).await.expect("finalized block");
		assert!(alone.number >= now.finalized.number, "finalized went back to {alone:?}");
	}
	rig.hub_only("heads", &mark);

	assert!(first.best.number >= first.finalized.number);
	assert_eq!(finalized[0].number.max(first.finalized.number), finalized[0].number);
	for head in &finalized {
		let plain = rig.plain_block(head.hash).await;
		assert_eq!(plain.number, head.number, "number of finalized {:?}", head.hash);
		assert_eq!(rig.plain.hash_at(head.number).await, Some(head.hash), "canonical hash");
	}
	let mut best_known = 0;
	for head in &best {
		if let Some(plain) = rig.plain.block(head.hash).await {
			assert_eq!(plain.number, head.number, "number of best {:?}", head.hash);
			best_known += 1;
		}
	}
	let numbers =
		|heads: &[HashAndNumber]| heads.iter().map(|head| head.number).collect::<Vec<_>>();
	println!(
		"PASS heads: finalized {:?}, best {:?}, {best_known}/{} best blocks known to the plain node with the same number, merged stream order inversions {stream_inversions}",
		numbers(&finalized),
		numbers(&best),
		best.len()
	);
}

/// Block reads: the header hash and number, body and events the hub reads at
/// finalized blocks equal the plain node's, byte for byte, with no legacy
/// frame.
async fn check_block_reads(rig: &Rig) {
	rig.ready().await;
	let hub = rig.hub();
	let mark = rig.recorder.tally();
	let mut finalized = hub.heads(WatchedHead::Finalized);

	let mut read = Vec::new();
	for _ in 0..4 {
		let head = next_head(&mut finalized).await;
		let block = hub_block(&hub, head).await.expect("the hub reads a finalized block");
		assert_eq!(block.block, head);
		// A light client's peers refuse a block asked for too often, so there
		// the hashes are read through the trait on every other block only.
		let extrinsic_hashes = if rig.access == Access::FullNode || read.len() % 2 == 0 {
			rig.chain
				.extrinsic_hashes(rig.genesis, head)
				.await
				.expect("extrinsic hashes")
				.expect("a known block")
		} else {
			hashes(&block.body)
		};
		let number = rig.chain.block_number(rig.genesis, head.hash).await.expect("block number");
		let hash = rig.chain.block_hash(rig.genesis, head.number).await.expect("block hash");
		assert_eq!(number, Some(head.number));
		assert_eq!(hash, Some(head.hash));
		if rig.access == Access::FullNode || read.len() % 2 == 1 {
			let outcome = rig.chain.dispatch_outcome(rig.genesis, head, extrinsic_hashes[0]).await;
			if outcome.is_err() {
				let parts = dispatch_parts(&hub, head).await;
				println!("dispatch_outcome of {head:?} failed, its hub reads: {parts}");
			}
			let outcome = outcome.expect("dispatch outcome");
			assert_eq!(outcome, Some(DispatchOutcome::Succeeded), "the first inherent succeeded");
		}
		read.push((block, extrinsic_hashes));
	}
	rig.hub_only("block reads", &mark);

	for (block, extrinsic_hashes) in &read {
		let hash = block.block.hash;
		let plain = rig.plain_block(hash).await;
		let events = rig.plain.events(hash).await;
		assert_eq!(plain.header_hash, hash, "the plain header hashes to the hub's hash");
		assert_eq!(plain.number, block.block.number);
		assert_eq!(plain.body, block.body, "body of {hash:?}");
		assert_eq!(events, block.events, "events of {hash:?}");
		assert_eq!(&hashes(&plain.body), extrinsic_hashes);
		println!(
			"block {} {}: header hash equal, {} extrinsics ({} bytes) equal, {} event bytes equal",
			block.block.number,
			short(hash),
			block.body.len(),
			block.body.iter().map(Vec::len).sum::<usize>(),
			events.len()
		);
	}
	println!("PASS block reads: {} finalized blocks byte equal", read.len());
}

/// The legacy fallback: a finalized block far below the follow is read on
/// the legacy path, and every legacy method it takes is listed.
async fn check_old_block(rig: &Rig) {
	let heads = rig.ready().await;
	let depth = if rig.access == Access::FullNode { 1000 } else { 30 };
	let number = heads.finalized.number - depth;
	let plain_hash = rig.plain.hash_at(number).await.expect("an old block");
	let plain = rig.plain_block(plain_hash).await;

	let step = |what: &str, mark: &Tally, started: Instant| {
		println!(
			"[old block] {what} took {:?} and sent {:?}",
			started.elapsed(),
			rig.recorder.since(mark)
		);
	};

	let (mark, started) = (rig.recorder.tally(), Instant::now());
	let by_height = rig.chain.block_hash(rig.genesis, number).await;
	step("block_hash by height", &mark, started);
	match (rig.access, &by_height) {
		(Access::FullNode, by_height) => {
			assert_eq!(by_height.as_ref().expect("block hash"), &Some(plain_hash));
		},
		// The light client gives no hash by height.
		(Access::LightClient, by_height) => {
			println!("[old block] light client by height: {by_height:?}")
		},
	}

	let (mark, started) = (rig.recorder.tally(), Instant::now());
	let number_of = rig.chain.block_number(rig.genesis, plain_hash).await.expect("block number");
	step("block_number", &mark, started);
	assert_eq!(number_of, Some(number));

	let (mark, started) = (rig.recorder.tally(), Instant::now());
	let at = HashAndNumber { hash: plain_hash, number };
	let extrinsics = rig.chain.extrinsic_hashes(rig.genesis, at).await;
	step("extrinsic_hashes", &mark, started);
	assert_eq!(extrinsics.expect("extrinsic hashes"), Some(hashes(&plain.body)));

	let (mark, started) = (rig.recorder.tally(), Instant::now());
	let outcome = rig.chain.dispatch_outcome(rig.genesis, at, hashes(&plain.body)[0]).await;
	step("dispatch_outcome", &mark, started);
	assert_eq!(outcome.expect("dispatch outcome"), Some(DispatchOutcome::Succeeded));

	// A hash the hub was never told of, below the follow's finalized block:
	// the hub will not report it, so the read goes to the fallback at once.
	let unlisted = rig.plain.hash_at(number - 1).await.expect("an older block");
	let unlisted_block = rig.plain_block(unlisted).await;
	let (mark, started) = (rig.recorder.tally(), Instant::now());
	let unlisted = HashAndNumber { hash: unlisted, number: number - 1 };
	let extrinsics = rig.chain.extrinsic_hashes(rig.genesis, unlisted).await;
	step("extrinsic_hashes of an unlisted hash", &mark, started);
	assert!(started.elapsed() < Duration::from_secs(10), "an unlisted old block waits for the hub");
	assert_eq!(extrinsics.expect("extrinsic hashes"), Some(hashes(&unlisted_block.body)));

	rig.recorder.report("old block");
	println!("PASS old block {number}: the legacy fallback answers and equals the plain read");
}

/// The verdict in a `TransactionValidity`, split as Subxt splits it.
fn verdict(output: &[u8]) -> Result<ValidationResult, String> {
	let undecodable = |error: parity_scale_codec::Error| error.to_string();
	match output {
		[0, valid @ ..] => TransactionValid::decode(&mut &*valid)
			.map(ValidationResult::Valid)
			.map_err(undecodable),
		[1, 0, invalid @ ..] => TransactionInvalid::decode(&mut &*invalid)
			.map(ValidationResult::Invalid)
			.map_err(undecodable),
		[1, 1, unknown @ ..] => TransactionUnknown::decode(&mut &*unknown)
			.map(ValidationResult::Unknown)
			.map_err(undecodable),
		other => Err(format!("unexpected validation result {}", hex0x(other))),
	}
}

/// Validation: for one extrinsic at one block hash, the hub's runtime call
/// answers the same bytes as a legacy `state_call`, and `validate` reports
/// the verdict those bytes hold.
async fn check_validation(rig: &Rig, extrinsics: &[(String, Vec<u8>)]) {
	rig.ready().await;
	let hub = rig.hub();
	let mark = rig.recorder.tally();
	let mut compared = Vec::new();
	for (label, extrinsic) in extrinsics {
		let extrinsic = extrinsic.as_slice();
		let at_best = hub
			.run(At::Best, |lease| async move {
				let mut arguments = vec![2u8];
				arguments.extend_from_slice(extrinsic);
				lease.block().hash.encode_to(&mut arguments);
				let output = lease.call(VALIDATE_TRANSACTION, &arguments).await;
				Ok::<_, HubError>((lease.block(), arguments, output))
			})
			.await
			.expect("a lease on the best block");
		let validated = rig
			.chain
			.validate(rig.genesis, &EncodedExtrinsic::new(extrinsic.to_vec()))
			.await;
		compared.push((label, at_best, validated));
	}
	rig.hub_only("validation", &mark);

	for (label, (block, arguments, hub_output), validated) in compared {
		// The plain node may trail the light client's best block.
		rig.plain_block(block.hash).await;
		let plain = rig.plain.state_call(VALIDATE_TRANSACTION, &arguments, block.hash).await;
		match (&hub_output, &plain) {
			(Ok(hub_output), Ok(plain)) => {
				assert_eq!(hub_output, plain, "{label}: verdict bytes at {:?}", block.hash);
				let expected = verdict(plain).expect("a verdict");
				let validated = validated.expect("validate answers");
				assert_eq!(format!("{validated:?}"), format!("{expected:?}"), "{label}: validate");
				println!(
					"{label}: at {} {} hub == legacy == {} -> {expected:?}",
					block.number,
					short(block.hash),
					hex0x(plain)
				);
			},
			(Err(hub_error), Err(plain_error)) => {
				assert!(validated.is_err(), "{label}: validate answered {validated:?}");
				println!(
					"{label}: at {} {} both refuse: hub {hub_error:?}, legacy {plain_error}, validate {:?}",
					block.number,
					short(block.hash),
					validated.err()
				);
			},
			_ => panic!("{label}: hub {hub_output:?} but legacy {plain:?}"),
		}
	}
	// A light client cannot reach the chain for a while after the call its
	// peers trap on, so the checks after this one wait for it.
	let started = Instant::now();
	let account = AccountId32([0x22; 32]);
	while let Err(failure) = rig.chain.next_nonce(rig.genesis, &account).await {
		println!("after the undecodable bytes, {:?}: {failure:?}", started.elapsed());
		assert!(started.elapsed() < HEAD_WAIT, "the chain stayed out of reach");
		tokio::time::sleep(Duration::from_secs(3)).await;
	}
	println!("the chain answers a call {:?} after the undecodable bytes", started.elapsed());
	println!("PASS validation: {} extrinsics", extrinsics.len());
}

/// The signer of a V4 signed extrinsic addressed by account id.
fn v4_signer(extrinsic: &[u8]) -> Option<AccountId32> {
	let mut rest = extrinsic;
	Compact::<u32>::decode(&mut rest).ok()?;
	match rest {
		[0x84, 0x00, account @ ..] => Some(AccountId32(account.get(..32)?.try_into().ok()?)),
		_ => None,
	}
}

/// Extrinsics signed by up to `want` different accounts, from the newest
/// finalized blocks of the plain node.
async fn recent_signed(plain: &PlainNode, want: usize) -> Vec<(AccountId32, Vec<u8>)> {
	let mut signed = Vec::<(AccountId32, Vec<u8>)>::new();
	let mut number =
		plain.block(plain.finalized().await).await.expect("the finalized block").number;
	for _ in 0..25 {
		let reads: FuturesUnordered<_> = (0..40)
			.map(|back| async move {
				let hash = plain.hash_at(number - back).await?;
				plain.block(hash).await
			})
			.collect();
		for block in reads.collect::<Vec<_>>().await.into_iter().flatten() {
			for extrinsic in block.body {
				let Some(signer) = v4_signer(&extrinsic) else { continue };
				if signed.iter().all(|(known, _)| *known != signer) {
					signed.push((signer, extrinsic));
				}
			}
		}
		if signed.len() >= want {
			break;
		}
		number -= 40;
	}
	signed.truncate(want);
	println!("signers found in recent blocks: {}", signed.len());
	signed
}

/// Nonces: `next_nonce` equals the legacy `system_accountNextIndex` read just
/// before or just after it.
async fn check_nonces(rig: &Rig) {
	rig.ready().await;
	let mut accounts: Vec<_> = recent_signed(&rig.plain, 4)
		.await
		.into_iter()
		.map(|(account, _)| account)
		.collect();
	assert!(!accounts.is_empty(), "no signed extrinsic in recent blocks");
	// An account that never signed.
	accounts.push(AccountId32([0x22; 32]));

	let mark = rig.recorder.tally();
	let mut hub_only_reads = Vec::new();
	for account in &accounts {
		let mut tries = Vec::new();
		let matched = loop {
			let before = rig.plain.next_index(account).await;
			let nonce = rig.chain.next_nonce(rig.genesis, account).await.expect("next nonce");
			let after = rig.plain.next_index(account).await;
			tries.push((before, nonce, after));
			if nonce == before || nonce == after {
				break nonce;
			}
			assert!(tries.len() < 6, "{account}: hub and legacy never agreed: {tries:?}");
			tokio::time::sleep(Duration::from_secs(6)).await;
		};
		println!("{account}: next nonce {matched}, (legacy, hub, legacy) reads {tries:?}");
		hub_only_reads.push(matched);
	}
	rig.hub_only("nonces", &mark);
	assert!(hub_only_reads.iter().any(|nonce| *nonce > 0), "no account with a nonce");
	println!("PASS nonces: {} accounts", accounts.len());
}

/// What [`search`] found, as the durable search reports it.
#[derive(Debug, PartialEq, Eq)]
enum Searched {
	Found { block: HashAndNumber, outcome: Option<DispatchOutcome> },
	NotFound { read_advanced_to: Option<u64> },
}

/// The durable search of `durable/search.rs`, which is private to its module:
/// the same three `BlockBackend` reads per block, in the same order.
async fn search(rig: &Rig, from: u64, to: u64, tx_hash: H256) -> Searched {
	let mut read_advanced_to = None;
	let mut unbroken = true;
	for number in from..=to {
		let hash = rig.chain.block_hash(rig.genesis, number).await.ok().flatten();
		let body = match hash {
			Some(hash) => {
				let block = HashAndNumber { hash, number };
				rig.chain.extrinsic_hashes(rig.genesis, block).await.ok().flatten()
			},
			None => None,
		};
		let (Some(hash), Some(body)) = (hash, body) else {
			unbroken = false;
			continue;
		};
		let block = HashAndNumber { hash, number };
		if body.contains(&tx_hash) {
			let outcome =
				rig.chain.dispatch_outcome(rig.genesis, block, tx_hash).await.ok().flatten();
			return Searched::Found { block, outcome };
		}
		if unbroken {
			read_advanced_to = Some(number);
		}
	}
	Searched::NotFound { read_advanced_to }
}

/// Durable held blocks: under a hold the hub scans every finalized block it
/// reports, the record equals the plain reads, and a search over the record
/// finds a landed extrinsic at its block with no block read on the wire.
async fn check_held_blocks(rig: &Rig) {
	rig.ready().await;
	let hub = rig.hub();
	let mark = rig.recorder.tally();
	let hold = rig.chain.hold_finalized(rig.genesis).await.expect("a hold");
	let mut finalized = hub.heads(WatchedHead::Finalized);

	let first = next_head(&mut finalized).await;
	let mut last = first;
	while last.number < first.number + 4 {
		last = next_head(&mut finalized).await;
	}
	// No block past `last` is scanned from here on.
	hold.update(Some(first.number), Some(last.number));

	let mut held = Vec::new();
	for number in first.number..=last.number {
		let at_height = hub.at_height(number).await.expect("the hub answers");
		let AtHeight::Block(hash) = at_height else {
			panic!("height {number} under the hold is {at_height:?}");
		};
		let scanned = hub.scanned(hash).await.expect("the hub answers");
		let scanned = scanned.unwrap_or_else(|| panic!("block {number} {hash:?} was not scanned"));
		assert_eq!(scanned.block, HashAndNumber { hash, number });
		held.push(scanned);
	}
	rig.hub_only("held blocks, scanning", &mark);
	let sent = rig.recorder.since(&mark);
	println!(
		"scanned {} blocks {}..={} with {:?} body and {:?} storage operations",
		held.len(),
		first.number,
		last.number,
		sent.get("chainHead_v1_body"),
		sent.get("chainHead_v1_storage")
	);

	for scanned in &held {
		let hash = scanned.block.hash;
		let plain = rig.plain_block(hash).await;
		assert_eq!(plain.header_hash, hash);
		assert_eq!(plain.number, scanned.block.number);
		assert_eq!(hashes(&plain.body), scanned.extrinsics, "extrinsics of {hash:?}");
		assert_eq!(rig.plain.events(hash).await, scanned.events, "events of {hash:?}");
		assert_eq!(rig.plain.hash_at(scanned.block.number).await, Some(hash));
	}

	// Past the next finalized block and the unpin wait, the node holds none
	// of the scanned blocks for the hub.
	let past = next_head(&mut finalized).await;
	assert!(past.number > last.number);
	tokio::time::sleep(Duration::from_secs(15)).await;

	let mark = rig.recorder.tally();
	let target = &held[held.len() / 2];
	let unique = held
		.iter()
		.filter(|block| block.extrinsics.contains(&target.extrinsics[0]))
		.count();
	assert_eq!(unique, 1, "the first inherent is in one block only");
	for tx_hash in [target.extrinsics[0], *target.extrinsics.last().expect("an extrinsic")] {
		let found = search(rig, first.number, last.number, tx_hash).await;
		// An inherent with the same bytes in several blocks has one hash, and
		// the search stops at the first block holding it.
		let landed = held
			.iter()
			.find(|scanned| scanned.extrinsics.contains(&tx_hash))
			.expect("the target block holds it");
		let expected =
			Searched::Found { block: landed.block, outcome: Some(DispatchOutcome::Succeeded) };
		assert_eq!(found, expected, "search for {tx_hash:?}");
		println!("search {}..={} for {tx_hash:?}: {found:?}", first.number, last.number);
	}
	let absent = search(rig, first.number, last.number, H256([0x5a; 32])).await;
	assert_eq!(absent, Searched::NotFound { read_advanced_to: Some(last.number) });
	let sent = rig.recorder.since(&mark);
	rig.hub_only("held blocks, searching", &mark);
	for method in ["chainHead_v1_body", "chainHead_v1_storage"] {
		assert!(!sent.contains_key(method), "the search sent {method}: {sent:?}");
	}
	drop(hold);
	println!(
		"PASS held blocks: {} scanned blocks equal, search answered from the record",
		held.len()
	);
}

/// Stop and recovery: after the connection under the follow closes, the hub
/// follows again on a new connection, an open head stream keeps delivering,
/// and reads there keep the frame rules.
async fn check_recovery(rig: &Rig) {
	let before = rig.ready().await;
	let hub = rig.hub();
	let mut finalized = hub.heads(WatchedHead::Finalized);
	let mut best = hub.heads(WatchedHead::Best);
	next_head(&mut finalized).await;
	next_head(&mut best).await;
	let account = AccountId32([0x22; 32]);
	rig.chain
		.next_nonce(rig.genesis, &account)
		.await
		.expect("a nonce before the close");

	let connections = rig.recorder.connection_count();
	let mark = rig.recorder.tally();
	rig.recorder.close_all();
	let closed = Instant::now();
	println!("closed {connections} connection(s)");

	let after = loop {
		match rig.chain.heads(rig.genesis).await {
			Ok(heads) if rig.recorder.connection_count() > connections => break heads,
			Ok(heads) => println!("heads still answered on the closed connection: {heads:?}"),
			Err(failure) => println!("heads after {:?}: {failure:?}", closed.elapsed()),
		}
		assert!(closed.elapsed() < READY_WAIT, "the hub never recovered");
		tokio::time::sleep(Duration::from_millis(500)).await;
	};
	println!(
		"recovered {:?} after the close: finalized {} -> {}, best {} -> {}",
		closed.elapsed(),
		before.finalized.number,
		after.finalized.number,
		before.best.number,
		after.best.number
	);
	assert!(after.best.number >= after.finalized.number);
	assert!(after.finalized.number >= before.finalized.number);

	let head = loop {
		let head = next_head(&mut finalized).await;
		if head.number >= after.finalized.number {
			break head;
		}
	};
	// Heads queued before the close come first.
	let best_head = loop {
		let head = next_head(&mut best).await;
		if head.number >= after.finalized.number {
			break head;
		}
	};
	println!(
		"streams opened before the close delivered finalized {} and best {}",
		head.number, best_head.number
	);

	let newest = rig.chain.finalized_block(rig.genesis).await.expect("finalized block");
	let block = hub_block(&hub, newest).await.expect("a block read after recovery");
	let plain = rig.plain_block(newest.hash).await;
	assert_eq!(plain.body, block.body);
	assert_eq!(rig.plain.events(newest.hash).await, block.events);
	let nonce = rig
		.chain
		.next_nonce(rig.genesis, &account)
		.await
		.expect("a nonce after recovery");
	assert_eq!(nonce, rig.plain.next_index(&account).await);
	// An extrinsic the runtime decodes: one it traps on leaves a light client
	// unable to reach the chain for a while.
	let inherent = EncodedExtrinsic::new(plain.body[0].clone());
	let verdict = rig
		.chain
		.validate(rig.genesis, &inherent)
		.await
		.expect("a verdict after recovery");
	println!("validate after recovery: {verdict:?}");

	rig.hub_only("recovery", &mark);
	assert!(rig.recorder.connection_count() > connections, "no new connection was opened");
	println!(
		"PASS recovery: reads on connection {} byte equal",
		rig.recorder.connection_count() - 1
	);
}

/// The extension versions the CLI answers: People and Asset Hub on pipeline
/// 1.
fn extrinsic_service(chain: &ChainRuntime) -> ExtrinsicService {
	let chains = [(PEOPLE.genesis(), 1), (ASSET_HUB.genesis(), 1)]
		.map(|(genesis, extension_version)| ChainExtensionVersion {
			genesis_hash: genesis.0,
			extension_version,
		})
		.to_vec();
	let versions = FixedExtensionVersions(ExtensionVersionMap { chains });
	ExtrinsicService::over_chain(chain.clone(), Arc::new(versions))
}

/// One extrinsic the builder makes for `live` over `chain`, which the runtime
/// decodes and refuses: a dotNS registration with an unverifiable proof on
/// Asset Hub, a store by an unfunded account on Bulletin.
async fn built_extrinsic(live: LiveChain, chain: &ChainRuntime) -> Option<(String, Vec<u8>)> {
	let extrinsics = extrinsic_service(chain);
	let genesis = live.genesis();
	if live.name == BULLETIN.name {
		let signer = Sr25519Signer::from_secret_bytes(&[0x07; 64]).expect("a signer");
		let built = build_signed_store_transaction(&extrinsics, genesis, &signer, b"live")
			.await
			.expect("build");
		return Some(("built store".to_string(), built.extrinsic.bytes().to_vec()));
	}
	if live.name != ASSET_HUB.name {
		return None;
	}
	let keypair = schnorrkel::MiniSecretKey::from_bytes(&[0x09; 32])
		.expect("a mini secret")
		.expand_to_keypair(schnorrkel::ExpansionMode::Ed25519);
	let who = Sr25519Signer::from_keypair(&keypair);
	let authorizer = AsDotnsGatewayExtension {
		ring_proof: vec![0xEE; 785],
		ring_index: 0,
		revision: 0,
		who: &who,
	};
	let call = RegisterNameCallArgs {
		who: [0x22; 32],
		label: b"livefollowhubcheck".to_vec(),
		link: Link::None([0x04; 65]),
	};
	let built = extrinsics
		.build_mortal_extrinsic(genesis)
		.with_call_args("DotnsGateway", "register_name", call)
		.with_extension(authorizer)
		.with_restrict_origins(true)
		.build()
		.await
		.expect("build");
	Some(("built dotNS registration".to_string(), built.extrinsic.bytes().to_vec()))
}

/// Extrinsics to validate: one the builder made on a runtime of its own, a
/// signed one and an inherent that recent blocks included, and bytes no
/// runtime decodes.
async fn extrinsics_to_validate(rig: &Rig) -> Vec<(String, Vec<u8>)> {
	let builder = Rig::new(Access::FullNode, rig.live);
	let mut extrinsics: Vec<_> =
		built_extrinsic(rig.live, &builder.chain).await.into_iter().collect();
	if let Some((signer, extrinsic)) = recent_signed(&rig.plain, 1).await.pop() {
		extrinsics.push((format!("included extrinsic of {signer}"), extrinsic));
	}
	let finalized = rig.plain.finalized().await;
	let inherent = rig
		.plain
		.block(finalized)
		.await
		.expect("the finalized block")
		.body
		.swap_remove(0);
	extrinsics.push(("included inherent".to_string(), inherent));
	extrinsics.push(("undecodable bytes".to_string(), vec![0xff; 8]));
	extrinsics
}

/// Two follows: with Subxt's client open on the same connection as the
/// hub's reads, the connection holds the hub's follow and Subxt's, and no
/// third. Every legacy method the client and an extrinsic build send is
/// listed.
async fn check_two_follows(rig: &Rig) {
	rig.ready().await;
	let legacy = |sent: &Tally| {
		sent.iter()
			.filter(|(method, _)| is_legacy(method))
			.map(|(method, count)| format!("{method} x{count}"))
			.collect::<Vec<_>>()
	};

	let mark = rig.recorder.tally();
	let wait = Duration::from_secs(90);
	let Ok(client) =
		tokio::time::timeout(wait, rig.chain.online_client(rig.genesis.as_bytes())).await
	else {
		rig.stuck("opening Subxt's client", &mark)
	};
	let client = client.expect("Subxt's client");
	let Ok(at) = tokio::time::timeout(wait, client.at_current_block()).await else {
		rig.stuck("Subxt's at_current_block", &mark)
	};
	let at = at.expect("Subxt's current block");
	let sent = rig.recorder.since(&mark);
	println!("[subxt client] at block {}, sent: {sent:?}", at.block_number());
	println!("[subxt client] legacy methods: {:?}", legacy(&sent));

	let mark = rig.recorder.tally();
	let built = built_extrinsic(rig.live, &rig.chain).await;
	let sent = rig.recorder.since(&mark);
	println!("[build] sent: {sent:?}");
	println!("[build] legacy methods: {:?}", legacy(&sent));

	let mark = rig.recorder.tally();
	let account = AccountId32([0x22; 32]);
	// One the runtime decodes: the built one, or an inherent a block included.
	let extrinsic = match built {
		Some((_, extrinsic)) => extrinsic,
		None => {
			let finalized = rig.plain.finalized().await;
			rig.plain_block(finalized).await.body.swap_remove(0)
		},
	};
	let extrinsic = EncodedExtrinsic::new(extrinsic);
	// One block read beside the burst: a light client's peers refuse a block
	// asked for too often.
	let reads: FuturesUnordered<_> = (0..20)
		.map(|_| async {
			rig.chain.heads(rig.genesis).await.expect("heads");
			rig.chain.next_nonce(rig.genesis, &account).await.expect("a nonce");
			rig.chain.validate(rig.genesis, &extrinsic).await.expect("a verdict");
		})
		.collect();
	let started = Instant::now();
	let finalized = rig.chain.finalized_block(rig.genesis).await.expect("finalized block");
	let hub = rig.hub();
	let (block, read) = futures::join!(hub_block(&hub, finalized), reads.collect::<Vec<_>>());
	block.expect("a block read beside the burst");
	println!(
		"burst of {} x (heads, nonce, validate) and a block read took {:?}",
		read.len(),
		started.elapsed()
	);
	let Ok(after) = tokio::time::timeout(wait, client.at_current_block()).await else {
		rig.stuck("Subxt's at_current_block after the burst", &mark)
	};
	let after = after.expect("a block");
	println!("Subxt's client reads block {} after the burst", after.block_number());
	rig.hub_only("hub reads beside Subxt's follow", &mark);
	let connections = rig.recorder.connections.lock().unwrap();
	let most = connections.iter().map(|(_, frames)| frames.lock().unwrap().most_follows).max();
	assert_eq!(most, Some(MOST_FOLLOWS), "the hub's follow and Subxt's");
	println!("PASS two follows");
}

/// The hub's heads against a live full node.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs network access to a live paseo-next-v2 node"]
async fn full_node_heads_advance_with_best_at_or_above_finalized() {
	check_heads(&Rig::new(Access::FullNode, LiveChain::chosen())).await;
}

/// The hub's block reads against a live full node's legacy reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs network access to a live paseo-next-v2 node"]
async fn full_node_block_reads_equal_the_legacy_reads() {
	check_block_reads(&Rig::new(Access::FullNode, LiveChain::chosen())).await;
}

/// The legacy fallback for a block below the follow, on a live full node.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs network access to a live paseo-next-v2 node"]
async fn full_node_old_block_is_read_on_the_legacy_path() {
	check_old_block(&Rig::new(Access::FullNode, LiveChain::chosen())).await;
}

/// The hub's validation against a live full node's legacy `state_call`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs network access to a live paseo-next-v2 node"]
async fn full_node_validation_equals_the_legacy_call() {
	let rig = Rig::new(Access::FullNode, LiveChain::chosen());
	let extrinsics = extrinsics_to_validate(&rig).await;
	check_validation(&rig, &extrinsics).await;
}

/// The hub's next nonce against a live full node's `system_accountNextIndex`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs network access to a live paseo-next-v2 node"]
async fn full_node_next_nonce_equals_the_legacy_index() {
	check_nonces(&Rig::new(Access::FullNode, LiveChain::chosen())).await;
}

/// The hub's scan record under a hold against a live full node.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs network access to a live paseo-next-v2 node"]
async fn full_node_held_blocks_equal_the_legacy_reads_and_answer_a_search() {
	check_held_blocks(&Rig::new(Access::FullNode, LiveChain::chosen())).await;
}

/// The hub following again after its full node connection closes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs network access to a live paseo-next-v2 node"]
async fn full_node_reads_recover_after_the_connection_closes() {
	check_recovery(&Rig::new(Access::FullNode, LiveChain::chosen())).await;
}

/// The hub's follow beside Subxt's on one full node connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs network access to a live paseo-next-v2 node"]
async fn full_node_connection_holds_two_follows_at_most() {
	check_two_follows(&Rig::new(Access::FullNode, LiveChain::chosen())).await;
}

/// Every check in turn on one runtime, which a light client syncs once for.
/// `LIVE_FOLLOW_HUB_CHECKS` names the checks to run, all of them by default.
async fn every_check(rig: &Rig) {
	let chosen = std::env::var("LIVE_FOLLOW_HUB_CHECKS").ok();
	let runs = |check: &str| {
		let run = chosen
			.as_deref()
			.is_none_or(|checks| checks.split(',').any(|name| name == check));
		if run {
			println!("-- {:?}: {check} --", rig.access);
		}
		run
	};
	// Opt in only: it prints what the peers serve and costs a light client
	// its block requests for a while.
	if chosen.is_some() && runs("repeated-bodies") {
		check_repeated_bodies(rig).await;
	}
	if chosen.is_some() && runs("subxt-after-close") {
		check_subxt_after_close(rig, false).await;
	}
	if chosen.is_some() && runs("subxt-after-close-with-hub") {
		check_subxt_after_close(rig, true).await;
	}
	if runs("heads") {
		check_heads(rig).await;
	}
	if runs("blocks") {
		check_block_reads(rig).await;
	}
	if runs("validation") {
		let extrinsics = extrinsics_to_validate(rig).await;
		check_validation(rig, &extrinsics).await;
	}
	if runs("nonces") {
		check_nonces(rig).await;
	}
	if runs("held") {
		check_held_blocks(rig).await;
	}
	if runs("old") {
		check_old_block(rig).await;
	}
	if runs("recovery") {
		check_recovery(rig).await;
	}
	if runs("two-follows") {
		check_two_follows(rig).await;
	}
}

/// Every check in turn on one full node connection and its replacement.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs network access to a live paseo-next-v2 node"]
async fn full_node_passes_every_check_on_one_runtime() {
	every_check(&Rig::new(Access::FullNode, LiveChain::chosen())).await;
}

/// Every check in turn on one light client, against the full node's legacy
/// reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs network access to the paseo-next-v2 network and its full node"]
async fn light_client_reads_equal_the_full_node_legacy_reads() {
	every_check(&Rig::new(Access::LightClient, LiveChain::chosen())).await;
}
