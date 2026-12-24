//! Scripted json-rpc chain provider for tests: each request frame is answered
//! by a closure, and tests push notifications through the same stream.

use std::sync::{
	Arc, Mutex,
	atomic::{AtomicUsize, Ordering},
};

use futures::{
	channel::mpsc as fut_mpsc,
	stream::{BoxStream, StreamExt},
};
use parity_scale_codec::Encode;
use serde_json::{Value, json};
use sp_crypto_hashing::blake2_256;
use subxt::{
	config::substrate::{Digest, SubstrateHeader},
	utils::H256,
};

use crate::{
	Spawner,
	chain_runtime::{ChainRuntime, RuntimeChainProvider, RuntimeFailure},
	host_internal::extrinsic::tests::bulletin_runtime_call,
	platform::JsonRpcConnection,
	test_support::chain_halted_error,
	time::ManualTimer,
};

type Responder = Arc<dyn Fn(&[u8], &str) -> Vec<String> + Send + Sync>;

/// One connection's response sender. The provider and the connection hold the
/// same slot rather than a clone each, so dropping it through either ends that
/// connection's stream.
type SenderSlot = Mutex<Option<fut_mpsc::UnboundedSender<String>>>;

/// One connection's response stream, taken once by whoever reads it.
type ReceiverSlot = Mutex<Option<fut_mpsc::UnboundedReceiver<String>>>;

/// Provider that echoes a canned response for every request it sees,
/// driven by a `respond` closure. The closure receives each json-rpc
/// request string and returns the response frames the test wants the
/// server to deliver. Keeps the response loop synchronized with the
/// request stream so there is no race between `send` and the response
/// loop draining frames before pending requests have registered.
pub struct ScriptedProvider {
	respond: Responder,
	/// Every request frame the core sent, in order.
	pub sent: Arc<Mutex<Vec<String>>>,
	/// First connection's response sender; dropping it ends that connection's
	/// responses. Later connections each get their own.
	pub sender: Arc<SenderSlot>,
	/// Response senders for every connection after the first, in the order
	/// they were opened.
	later_senders: Arc<Mutex<Vec<Arc<SenderSlot>>>>,
	receiver: Arc<ReceiverSlot>,
	/// How many times the core asked for a connection.
	pub connect_calls: Arc<AtomicUsize>,
}

impl ScriptedProvider {
	/// Provider answering each request frame with `respond`'s frame, if any.
	pub fn new<F>(respond: F) -> Self
	where
		F: Fn(&str) -> Option<String> + Send + Sync + 'static,
	{
		Self::with_frames(move |request| respond(request).into_iter().collect())
	}

	/// Provider answering each request frame with every frame `respond`
	/// returns, delivered in order: a response followed by the notifications
	/// it starts.
	pub fn with_frames<F>(respond: F) -> Self
	where
		F: Fn(&str) -> Vec<String> + Send + Sync + 'static,
	{
		Self::per_chain(move |_genesis_hash, request| respond(request))
	}

	/// Provider answering each request frame with every frame `respond`
	/// returns for the genesis hash of the chain the request was sent to.
	pub fn per_chain<F>(respond: F) -> Self
	where
		F: Fn(&[u8], &str) -> Vec<String> + Send + Sync + 'static,
	{
		let (tx, rx) = fut_mpsc::unbounded();
		let first: Arc<SenderSlot> = Arc::new(Mutex::new(Some(tx)));
		Self {
			respond: Arc::new(respond),
			sent: Arc::new(Mutex::new(Vec::new())),
			sender: first,
			later_senders: Arc::new(Mutex::new(Vec::new())),
			receiver: Arc::new(Mutex::new(Some(rx))),
			connect_calls: Arc::new(AtomicUsize::new(0)),
		}
	}
}

struct ScriptedConnection {
	respond: Responder,
	/// The genesis hash of the chain the connection was opened for.
	genesis_hash: Vec<u8>,
	sent: Arc<Mutex<Vec<String>>>,
	/// This connection's own sender, so an answer goes back on the socket that
	/// asked rather than on whichever one connected first.
	sender: Arc<SenderSlot>,
	receiver: ReceiverSlot,
}

impl JsonRpcConnection for ScriptedConnection {
	fn send(&self, request: String) {
		self.sent.lock().unwrap().push(request.clone());
		let frames = (self.respond)(&self.genesis_hash, &request);
		if let Some(sender) = self.sender.lock().unwrap().as_ref() {
			for frame in frames {
				let _ = sender.unbounded_send(frame);
			}
		}
	}
	fn responses(&self) -> BoxStream<'static, String> {
		self.receiver
			.lock()
			.unwrap()
			.take()
			.expect("ScriptedConnection::responses called twice")
			.boxed()
	}

	fn close(&self) {
		self.sender.lock().unwrap().take();
	}
}

#[async_trait::async_trait]
impl RuntimeChainProvider for ScriptedProvider {
	async fn connect(
		&self,
		genesis_hash: Vec<u8>,
	) -> Result<Arc<dyn JsonRpcConnection>, RuntimeFailure> {
		self.connect_calls.fetch_add(1, Ordering::SeqCst);
		// The first connection takes the channel built with the provider, so
		// `notification_sender` keeps reaching it. Each later one gets its own.
		match self.receiver.lock().unwrap().take() {
			Some(receiver) => Ok(Arc::new(ScriptedConnection {
				respond: self.respond.clone(),
				genesis_hash,
				sent: self.sent.clone(),
				sender: self.sender.clone(),
				receiver: Mutex::new(Some(receiver)),
			})),
			None => {
				let (tx, rx) = fut_mpsc::unbounded();
				let slot: Arc<SenderSlot> = Arc::new(Mutex::new(Some(tx)));
				self.later_senders.lock().unwrap().push(slot.clone());
				Ok(Arc::new(ScriptedConnection {
					respond: self.respond.clone(),
					genesis_hash,
					sent: self.sent.clone(),
					sender: slot,
					receiver: Mutex::new(Some(rx)),
				}))
			},
		}
	}
}

/// Clone of the scripted notification sender, used by tests to push
/// asynchronous frames (e.g. follow events) into the response stream.
pub fn notification_sender(provider: &ScriptedProvider) -> fut_mpsc::UnboundedSender<String> {
	provider
		.sender
		.lock()
		.unwrap()
		.as_ref()
		.expect("notification sender available")
		.clone()
}

/// Returns a sender for pushing notifications to a connection opened after
/// the first one. `index` 0 is the second connection. Returns `None` if that
/// connection has not been opened yet.
pub fn later_notification_sender(
	provider: &ScriptedProvider,
	index: usize,
) -> Option<fut_mpsc::UnboundedSender<String>> {
	let senders = provider.later_senders.lock().unwrap();
	let slot = senders.get(index)?.lock().unwrap();
	slot.as_ref().cloned()
}

/// Find the json-rpc request id of the just-sent frame so the scripted
/// responder can mirror it back to the dispatcher.
pub fn extract_id(request: &str) -> Option<String> {
	let value: Value = serde_json::from_str(request).ok()?;
	value.get("id")?.as_str().map(ToString::to_string)
}

/// Poll the sent frames until `predicate` holds or about five seconds pass,
/// returning the frames seen last.
pub fn wait_for_sent(
	provider: &ScriptedProvider,
	predicate: impl Fn(&[String]) -> bool,
) -> Vec<String> {
	for _ in 0..500 {
		let sent = provider.sent.lock().unwrap().clone();
		if predicate(&sent) {
			return sent;
		}
		std::thread::sleep(std::time::Duration::from_millis(10));
	}
	provider.sent.lock().unwrap().clone()
}

/// How a scripted node refuses a follow.
#[derive(Clone, Copy)]
pub enum FollowRefusal {
	/// dotli's halt error.
	ChainHalted,
	/// A plain JSON-RPC error with this code.
	Error(i32),
}

/// A chainHead node serving the bulletin fixture, as scripted.
#[derive(Clone, Copy)]
pub struct ScriptedChainHead {
	/// How many follows it refuses before accepting one.
	pub refused_follows: usize,
	/// The answer to each refused follow.
	pub refusal: FollowRefusal,
	/// Whether it ever finishes a runtime call it started.
	pub finishes_calls: bool,
	/// How many header reads get dotli's halt error before one is served.
	pub halted_headers: usize,
	/// How many header reads go unanswered, so a test can close the
	/// connection under them.
	pub unanswered_headers: usize,
}

impl Default for ScriptedChainHead {
	fn default() -> Self {
		Self {
			refused_follows: 0,
			refusal: FollowRefusal::ChainHalted,
			finishes_calls: true,
			halted_headers: 0,
			unanswered_headers: 0,
		}
	}
}

impl ScriptedChainHead {
	/// The node, a core-scope runtime over it, and the runtime's manual clock.
	pub fn serve(self) -> (Arc<ScriptedProvider>, ChainRuntime, Arc<ManualTimer>) {
		let header = SubstrateHeader::<H256> {
			parent_hash: H256::zero(),
			number: 1,
			state_root: H256::zero(),
			extrinsics_root: H256::zero(),
			digest: Digest::default(),
		};
		let finalized = H256(blake2_256(&header.encode()));
		let follows = AtomicUsize::new(0);
		let headers = AtomicUsize::new(0);
		let unanswered = AtomicUsize::new(0);
		let operations = AtomicUsize::new(0);
		let provider = Arc::new(ScriptedProvider::with_frames(move |request| {
			let request: Value = serde_json::from_str(request).unwrap();
			let reply = |result: Value| {
				json!({"jsonrpc": "2.0", "id": request["id"], "result": result}).to_string()
			};
			let follow_event = |result: Value| {
				json!({
					"jsonrpc": "2.0",
					"method": "chainHead_v1_followEvent",
					"params": {"subscription": "follow", "result": result}
				})
				.to_string()
			};
			match request["method"].as_str().unwrap() {
				"chainHead_v1_follow"
					if follows.fetch_add(1, Ordering::SeqCst) < self.refused_follows =>
				{
					let error = match self.refusal {
						FollowRefusal::ChainHalted => chain_halted_error(),
						FollowRefusal::Error(code) => {
							json!({"code": code, "message": "follow refused"})
						},
					};
					vec![json!({"jsonrpc": "2.0", "id": request["id"], "error": error}).to_string()]
				},
				"chainHead_v1_follow" => vec![
					reply(json!("follow")),
					follow_event(json!({
						"event": "initialized",
						"finalizedBlockHashes": [finalized],
						"finalizedBlockRuntime": null
					})),
				],
				"chainHead_v1_header"
					if unanswered.fetch_add(1, Ordering::SeqCst) < self.unanswered_headers =>
				{
					Vec::new()
				},
				"chainHead_v1_header"
					if headers.fetch_add(1, Ordering::SeqCst) < self.halted_headers =>
				{
					vec![
						json!({"jsonrpc": "2.0", "id": request["id"], "error": chain_halted_error()})
							.to_string(),
					]
				},
				"chainHead_v1_header" => {
					vec![reply(json!(format!("0x{}", hex::encode(header.encode()))))]
				},
				"chainHead_v1_call" => {
					let operation_id =
						format!("call-{}", operations.fetch_add(1, Ordering::SeqCst));
					let started = reply(json!({"result": "started", "operationId": operation_id}));
					if !self.finishes_calls {
						return vec![started];
					}
					let output = bulletin_runtime_call(request["params"][2].as_str().unwrap())
						.expect("a runtime call the fixture answers");
					vec![
						started,
						follow_event(json!({
							"event": "operationCallDone",
							"operationId": operation_id,
							"output": format!("0x{}", hex::encode(output))
						})),
					]
				},
				_ => vec![reply(Value::Null)],
			}
		}));
		let timer = Arc::new(ManualTimer::default());
		let chain =
			ChainRuntime::new(provider.clone(), Spawner::for_test()).with_timer(timer.clone());
		(provider, chain, timer)
	}
}

/// How many `method` requests the core sent.
pub fn sent_count(provider: &ScriptedProvider, method: &str) -> usize {
	provider
		.sent
		.lock()
		.unwrap()
		.iter()
		.filter(|request| {
			serde_json::from_str::<Value>(request).is_ok_and(|request| request["method"] == method)
		})
		.count()
}
