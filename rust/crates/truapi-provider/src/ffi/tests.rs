use core::future::Future;
use std::{
	sync::{
		Mutex,
		mpsc::{Receiver, Sender, channel},
	},
	time::Duration,
};

use super::*;

/// Genesis hash of Paseo Next v2's relay, whose spec the catalog bundles.
/// Spec-local queries are answered from it without any network access.
fn catalog_relay() -> Vec<u8> {
	crate::test_stack::genesis(include_str!("../../networks/paseo.json")).to_vec()
}

/// Foreign listener stand-in: the real one lives in Swift or Kotlin, so this
/// exercises the same trait the bindings implement.
struct Collector {
	messages: Sender<String>,
	closed: Mutex<Option<Sender<ChainCloseReason>>>,
}

impl Collector {
	fn new() -> (Arc<Self>, Receiver<String>, Receiver<ChainCloseReason>) {
		let (messages, message_rx) = channel();
		let (closed, closed_rx) = channel();
		let collector = Arc::new(Collector { messages, closed: Mutex::new(Some(closed)) });
		(collector, message_rx, closed_rx)
	}
}

/// Fails on the message at `fail_at`, recording what it was asked to do.
struct FailingListener {
	fail_at: usize,
	delivered: Mutex<Vec<String>>,
	closed: Mutex<Option<ChainCloseReason>>,
	closes: Mutex<usize>,
	reason: String,
}

impl ChainMessageListener for FailingListener {
	fn on_message(&self, message: String) -> Result<(), ChainProviderError> {
		let mut delivered = self.delivered.lock().expect("not poisoned");
		delivered.push(message);
		(delivered.len() != self.fail_at)
			.ok_or_else(|| ChainProviderError::Listener { reason: self.reason.clone() })
	}

	fn on_closed(&self, reason: ChainCloseReason) -> Result<(), ChainProviderError> {
		*self.closed.lock().expect("not poisoned") = Some(reason);
		*self.closes.lock().expect("not poisoned") += 1;
		Ok(())
	}
}

/// Reads the connection at the moment it is told the connection closed, so
/// the ordering is observed rather than inferred from a final flag.
struct OrderingListener {
	connection: Arc<ClosingConnection>,
	fails: bool,
	closed_while_open: Mutex<Option<bool>>,
	closes: Mutex<usize>,
}

impl ChainMessageListener for OrderingListener {
	fn on_message(&self, _message: String) -> Result<(), ChainProviderError> {
		(!self.fails)
			.ok_or_else(|| ChainProviderError::Listener { reason: "cannot decode".to_string() })
	}

	fn on_closed(&self, _reason: ChainCloseReason) -> Result<(), ChainProviderError> {
		let open = !*self.connection.closed.lock().expect("not poisoned");
		*self.closed_while_open.lock().expect("not poisoned") = Some(open);
		*self.closes.lock().expect("not poisoned") += 1;
		Ok(())
	}
}

/// Records whether the pump closed it.
struct ClosingConnection {
	closed: Mutex<bool>,
}

impl JsonRpcConnection for ClosingConnection {
	fn send(&self, _request: String) {}

	fn responses(&self) -> BoxStream<'static, String> {
		Box::pin(futures::stream::empty())
	}

	fn close(&self) {
		*self.closed.lock().expect("not poisoned") = true;
	}
}

#[test]
fn the_pump_does_not_keep_its_connection_alive() {
	// The pump parks on a stream that only ends once the connection is
	// dropped and closed. A strong handle here would make that drop
	// unreachable, leaking the chain and the thread that waits on it.
	let connection: Arc<dyn JsonRpcConnection> =
		Arc::new(ClosingConnection { closed: Mutex::new(false) });
	let weak = Arc::downgrade(&connection);
	let listener = Arc::new(FailingListener {
		fail_at: usize::MAX,
		delivered: Mutex::new(Vec::new()),
		closed: Mutex::new(None),
		closes: Mutex::new(0),
		reason: "cannot decode".to_string(),
	});

	// Parked on a stream that never yields, which is where the pump spends
	// its life. Polled first so the future is actually running: an async
	// body executes nothing until then, so dropping before the first poll
	// would prove nothing.
	let mut pump =
		Box::pin(pump_responses(Box::pin(futures::stream::pending()), weak.clone(), listener));
	let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
	assert!(pump.as_mut().poll(&mut cx).is_pending());

	drop(connection);
	assert!(weak.upgrade().is_none(), "a parked pump must not hold its connection alive");
}

#[test]
fn a_dropped_connection_still_reports_the_listener_that_failed() {
	// `close()` ends the stream asynchronously, so a host that dropped its
	// handle can still have buffered frames pumped at it. If a listener
	// rejects one of those, the reason must not fall back to the variant a
	// host reads as an ordinary ending.
	let listener = Arc::new(FailingListener {
		fail_at: 1,
		delivered: Mutex::new(Vec::new()),
		closed: Mutex::new(None),
		closes: Mutex::new(0),
		reason: "cannot decode".to_string(),
	});
	let connection: Arc<dyn JsonRpcConnection> =
		Arc::new(ClosingConnection { closed: Mutex::new(false) });
	let weak = Arc::downgrade(&connection);
	drop(connection);
	assert!(weak.upgrade().is_none(), "the owner has already dropped it");

	block_on(pump_responses(
		Box::pin(futures::stream::iter(["late".to_string()])),
		weak,
		listener.clone(),
	));

	assert_eq!(
		*listener.closed.lock().expect("not poisoned"),
		Some(ChainCloseReason::ListenerFailed { reason: "cannot decode".to_string() })
	);
	// The fixture records the last call, so without this a second
	// `on_closed` on this path would pass unnoticed.
	assert_eq!(*listener.closes.lock().expect("not poisoned"), 1);
}

#[test]
fn a_host_is_told_once_and_after_any_close_the_pump_performs() {
	// Both listeners read the connection at the moment they are told, so an
	// `on_closed` that ran before `close()` fails here rather than passing
	// on the final state of a flag nothing timed.
	let pump = |fails: bool| {
		let connection = Arc::new(ClosingConnection { closed: Mutex::new(false) });
		let listener = Arc::new(OrderingListener {
			connection: connection.clone(),
			fails,
			closed_while_open: Mutex::new(None),
			closes: Mutex::new(0),
		});
		block_on(pump_responses(
			Box::pin(futures::stream::iter(["first".to_string()])),
			Arc::downgrade(&(connection.clone() as Arc<dyn JsonRpcConnection>)),
			listener.clone(),
		));
		listener
	};

	let failed = pump(true);
	assert_eq!(
		*failed.closes.lock().expect("not poisoned"),
		1,
		"a host that reconnects on teardown must not be told twice"
	);
	// The pump closed this one, so it must be closed before the host hears
	// about it: a host reconnecting inside `on_closed` would otherwise do
	// it against a handle still accepting sends.
	assert_eq!(*failed.closed_while_open.lock().expect("not poisoned"), Some(false));

	let ended = pump(false);
	assert_eq!(*ended.closes.lock().expect("not poisoned"), 1);
	// Nothing failed, so the pump closes nothing: the handle is the owner's
	// to drop, and `on_closed` reports the stream ending, not a close the
	// core performed.
	assert_eq!(*ended.closed_while_open.lock().expect("not poisoned"), Some(true));
}

/// The spawn site and `pump_responses` both hold a guard, so an inner drop
/// must restore rather than clear: the outer one has to survive the drop of
/// the listener `Arc`, which runs foreign destructor code on this thread
/// while `block_on` is still entered.
#[test]
fn a_nested_pump_guard_does_not_clear_the_outer_flag() {
	assert!(!PUMPING.get());
	let outer = PumpGuard::enter();
	assert!(PUMPING.get());
	{
		let _inner = PumpGuard::enter();
		assert!(PUMPING.get());
	}
	assert!(
		PUMPING.get(),
		"an inner guard's drop must not clear a flag the outer guard still owns"
	);
	drop(outer);
	assert!(!PUMPING.get());
}

#[test]
fn connecting_from_a_listener_callback_is_refused_rather_than_aborting() {
	// The pump thread is already inside `block_on`, and `connect` blocks
	// again; `futures` answers that with a panic, which `panic = "abort"`
	// turns into a dead app. Reconnecting from `on_closed` is exactly what
	// `ChainCloseReason` invites, so it has to be an error a host can read.
	struct ReconnectingListener {
		provider: Arc<ChainProvider>,
		result: Mutex<Option<Result<(), ChainProviderError>>>,
	}

	impl ChainMessageListener for ReconnectingListener {
		fn on_message(&self, _message: String) -> Result<(), ChainProviderError> {
			Ok(())
		}

		fn on_closed(&self, _reason: ChainCloseReason) -> Result<(), ChainProviderError> {
			let reconnected =
				self.provider.connect(vec![0u8; 32], Arc::new(SilentListener)).map(|_| ());
			*self.result.lock().expect("not poisoned") = Some(reconnected);
			Ok(())
		}
	}

	struct SilentListener;

	impl ChainMessageListener for SilentListener {
		fn on_message(&self, _message: String) -> Result<(), ChainProviderError> {
			Ok(())
		}

		fn on_closed(&self, _reason: ChainCloseReason) -> Result<(), ChainProviderError> {
			Ok(())
		}
	}

	let listener =
		Arc::new(ReconnectingListener { provider: ChainProvider::new(), result: Mutex::new(None) });
	let connection = Arc::new(ClosingConnection { closed: Mutex::new(false) });

	block_on(pump_responses(
		Box::pin(futures::stream::iter(["first".to_string()])),
		Arc::downgrade(&(connection as Arc<dyn JsonRpcConnection>)),
		listener.clone(),
	));

	let reconnected = listener
		.result
		.lock()
		.expect("not poisoned")
		.take()
		.expect("the listener was told the connection closed");
	std::assert_matches!(
		reconnected, Err(ChainProviderError::Connect { ref reason }) if reason.contains("listener callback"),
		"got {reconnected:?}"
	);
}

#[test]
fn a_listener_reason_is_bounded_before_it_crosses_back() {
	// The string is foreign-authored and unbounded at the source, and it
	// crosses the boundary twice.
	// Multi-byte on purpose: a bound written in bytes rather than
	// characters splits this mid-character, which panics, and `panic =
	// "abort"` on the shipping profile turns that into a process kill.
	let listener = Arc::new(FailingListener {
		fail_at: 1,
		delivered: Mutex::new(Vec::new()),
		closed: Mutex::new(None),
		closes: Mutex::new(0),
		reason: format!("HEAD{}", "\u{1f600}".repeat(CLOSE_REASON_MAX_CHARS * 2)),
	});
	let connection = Arc::new(ClosingConnection { closed: Mutex::new(false) });

	block_on(pump_responses(
		Box::pin(futures::stream::iter(["first".to_string()])),
		Arc::downgrade(&(connection.clone() as Arc<dyn JsonRpcConnection>)),
		listener.clone(),
	));

	let Some(ChainCloseReason::ListenerFailed { reason }) =
		listener.closed.lock().expect("not poisoned").clone()
	else {
		panic!("a failing listener closes with its own failure");
	};
	assert_eq!(reason.chars().count(), CLOSE_REASON_MAX_CHARS);
	assert!(reason.len() > CLOSE_REASON_MAX_CHARS, "counted in characters, not bytes");
	// The head is what names the failure, so a bound that kept the tail
	// would leave a host with an anonymous string.
	assert!(reason.starts_with("HEAD"), "the bound keeps the head, not the tail");
	// Astral chars are two UTF-16 code units each, so a bound counted in
	// those would land on half as many scalars.
	assert!(
		reason.encode_utf16().count() > CLOSE_REASON_MAX_CHARS,
		"counted in scalar values, not UTF-16 code units"
	);
	// The number is the contract a host reads in the doc, so pin the value
	// and not only the relationship to itself.
	assert_eq!(CLOSE_REASON_MAX_CHARS, 256);
}

/// The impl exists so an undeclared foreign exception becomes a rejection
/// instead of the generic converter's panic, which `panic = "abort"` would
/// turn into a process kill. It also bounds the reason on that path.
#[test]
fn an_undeclared_foreign_error_converts_and_is_bounded() {
	let thrown = format!("HEAD{}", "\u{1f600}".repeat(CLOSE_REASON_MAX_CHARS * 2));
	let error =
		ChainProviderError::from(uniffi::UnexpectedUniFFICallbackError::new(thrown.clone()));

	let ChainProviderError::Listener { reason } = error else {
		panic!("an undeclared foreign error is reported as a listener rejection");
	};
	assert_eq!(reason.chars().count(), CLOSE_REASON_MAX_CHARS);
	assert!(reason.starts_with("HEAD"), "the bound keeps the head");
	assert!(
		thrown.chars().count() > CLOSE_REASON_MAX_CHARS,
		"the fixture has to exceed the bound for this to mean anything"
	);
}

#[test]
fn a_stream_that_ends_on_its_own_closes_as_such() {
	let listener = Arc::new(FailingListener {
		fail_at: usize::MAX,
		delivered: Mutex::new(Vec::new()),
		closed: Mutex::new(None),
		closes: Mutex::new(0),
		reason: "cannot decode".to_string(),
	});
	let connection = Arc::new(ClosingConnection { closed: Mutex::new(false) });
	let responses = futures::stream::iter(["first", "second"].map(str::to_string));

	block_on(pump_responses(
		Box::pin(responses),
		Arc::downgrade(&(connection.clone() as Arc<dyn JsonRpcConnection>)),
		listener.clone(),
	));

	// The ordinary ending, and the one a host may safely reconnect after.
	assert_eq!(*listener.closed.lock().expect("not poisoned"), Some(ChainCloseReason::StreamEnded));
	// Nothing failed, so the pump has no reason to close the handle: that
	// is the caller's to drop.
	assert!(!*connection.closed.lock().expect("not poisoned"));
}

#[test]
fn a_failing_listener_ends_the_connection_rather_than_going_deaf() {
	let listener = Arc::new(FailingListener {
		fail_at: 2,
		delivered: Mutex::new(Vec::new()),
		closed: Mutex::new(None),
		closes: Mutex::new(0),
		reason: "cannot decode".to_string(),
	});
	let connection = Arc::new(ClosingConnection { closed: Mutex::new(false) });
	let responses = futures::stream::iter(["first", "second", "third"].map(str::to_string));

	block_on(pump_responses(
		Box::pin(responses),
		Arc::downgrade(&(connection.clone() as Arc<dyn JsonRpcConnection>)),
		listener.clone(),
	));

	// Pumping stops at the failure rather than calling the listener again
	// for every remaining response.
	assert_eq!(
		listener.delivered.lock().expect("not poisoned").as_slice(),
		&["first".to_string(), "second".to_string()]
	);
	// The host is told the connection closed, and told which way: a host
	// that reconnected on this would walk straight back into the failure
	// that closed it.
	assert_eq!(
		*listener.closed.lock().expect("not poisoned"),
		Some(ChainCloseReason::ListenerFailed { reason: "cannot decode".to_string() })
	);
	// And the connection is closed, so later sends are refused at the
	// source instead of queueing against a receiver that is gone.
	assert!(*connection.closed.lock().expect("not poisoned"));
}

impl ChainMessageListener for Collector {
	fn on_message(&self, message: String) -> Result<(), ChainProviderError> {
		let _ = self.messages.send(message);
		Ok(())
	}

	fn on_closed(&self, reason: ChainCloseReason) -> Result<(), ChainProviderError> {
		if let Some(closed) = self.closed.lock().expect("not poisoned").take() {
			let _ = closed.send(reason);
		}
		Ok(())
	}
}

#[test]
fn a_genesis_hash_of_the_wrong_length_is_rejected() {
	let (listener, _messages, _closed) = Collector::new();
	let error = ChainProvider::new()
		.connect(vec![0u8; 31], listener)
		.err()
		.expect("a 31-byte genesis must be rejected");
	std::assert_matches!(error, ChainProviderError::BadGenesis);
}

/// A loopback JSON-RPC node with `echo` and a three-tick `sub_ticks`
/// subscription. The runtime it runs on is returned with it: the tests
/// connect from a plain thread, as a foreign host does, so nothing
/// ambient may stand in for the provider's own runtime.
fn spawn_node() -> (String, tokio::runtime::Runtime, jsonrpsee::server::ServerHandle) {
	use jsonrpsee::{
		core::SubscriptionResult,
		server::{RpcModule, Server},
	};

	let runtime = tokio::runtime::Runtime::new().expect("node runtime starts");
	let (addr, handle) = runtime.block_on(async {
		let server = Server::builder().build("127.0.0.1:0").await.expect("loopback node binds");
		let addr = server.local_addr().expect("node has a local address");
		let mut module = RpcModule::new(());
		module
			.register_method("echo", |params, (), _extensions| {
				params.one::<String>().unwrap_or_default()
			})
			.expect("echo registers");
		module
			.register_subscription(
				"sub_ticks",
				"tick",
				"unsub_ticks",
				|_params, pending, _context, _extensions| async move {
					let sink = pending.accept().await?;
					for tick in 0..3u32 {
						sink.send(serde_json::value::to_raw_value(&tick)?).await?;
					}
					SubscriptionResult::Ok(())
				},
			)
			.expect("sub_ticks registers");
		(addr, server.start(module))
	});
	(format!("ws://{addr}"), runtime, handle)
}

fn recv(messages: &Receiver<String>) -> serde_json::Value {
	let message = messages.recv_timeout(Duration::from_secs(10)).expect("a message arrives");
	serde_json::from_str(&message).expect("messages are JSON")
}

/// Any genesis outside the catalog: an RPC provider serves whatever hash it
/// is given.
const NODE_CHAIN: [u8; 32] = [7; 32];

fn rpc_provider(url: String) -> Arc<ChainProvider> {
	ChainProvider::with_rpc_nodes(vec![RpcNode { genesis_hash: NODE_CHAIN.to_vec(), url }])
		.expect("a valid node")
}

#[test]
fn an_rpc_node_answers_requests_without_an_ambient_runtime() {
	let (url, _runtime, _node) = spawn_node();
	let (listener, messages, _closed) = Collector::new();
	let connection = rpc_provider(url).connect(NODE_CHAIN.to_vec(), listener).expect("connects");

	connection.send(r#"{"jsonrpc":"2.0","id":1,"method":"echo","params":["hi"]}"#.into());

	let answer = recv(&messages);
	assert_eq!(answer["id"], 1);
	assert_eq!(answer["result"], "hi");
}

#[test]
fn an_rpc_node_delivers_subscription_notifications() {
	let (url, _runtime, _node) = spawn_node();
	let (listener, messages, _closed) = Collector::new();
	let connection = rpc_provider(url).connect(NODE_CHAIN.to_vec(), listener).expect("connects");

	connection.send(r#"{"jsonrpc":"2.0","id":1,"method":"sub_ticks","params":[]}"#.into());

	let subscribed = recv(&messages);
	let subscription = subscribed["result"].clone();
	assert!(!subscription.is_null(), "{subscribed}");
	let ticks: Vec<_> = (0..3)
		.map(|_| {
			let notification = recv(&messages);
			assert_eq!(notification["method"], "tick");
			assert_eq!(notification["params"]["subscription"], subscription);
			notification["params"]["result"].clone()
		})
		.collect();
	assert_eq!(ticks, [0, 1, 2]);
}

/// A host that rotates between nodes builds one provider per node, so
/// those providers must not each need a runtime of their own.
#[test]
fn providers_for_several_nodes_share_the_runtime() {
	let (first_url, _first_runtime, _first) = spawn_node();
	let (second_url, _second_runtime, _second) = spawn_node();
	let (first_listener, first_messages, _) = Collector::new();
	let (second_listener, second_messages, _) = Collector::new();
	let first = rpc_provider(first_url)
		.connect(NODE_CHAIN.to_vec(), first_listener)
		.expect("first connects");
	let second = rpc_provider(second_url)
		.connect(NODE_CHAIN.to_vec(), second_listener)
		.expect("second connects");

	second.send(r#"{"jsonrpc":"2.0","id":2,"method":"echo","params":["two"]}"#.into());
	first.send(r#"{"jsonrpc":"2.0","id":1,"method":"echo","params":["one"]}"#.into());

	assert_eq!(recv(&first_messages)["result"], "one");
	assert_eq!(recv(&second_messages)["result"], "two");
}

#[test]
fn disconnecting_an_rpc_connection_closes_it() {
	let (url, _runtime, _node) = spawn_node();
	let (listener, _messages, closed) = Collector::new();
	let connection = rpc_provider(url).connect(NODE_CHAIN.to_vec(), listener).expect("connects");

	connection.disconnect();

	let reason = closed.recv_timeout(Duration::from_secs(10)).expect("on_closed fires");
	assert!(matches!(reason, ChainCloseReason::StreamEnded));
}

/// The provider does not reconnect: a node going away has to reach the host
/// as a close, or a host that replays its subscriptions on reconnect would
/// wait forever on a dead socket.
#[test]
fn a_node_dropping_the_socket_closes_the_connection() {
	let runtime = tokio::runtime::Runtime::new().expect("node runtime starts");
	let tcp = runtime
		.block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
		.expect("loopback node binds");
	let url = format!("ws://{}", tcp.local_addr().expect("node has a local address"));
	let (hang_up, hung_up) = tokio::sync::oneshot::channel::<()>();
	runtime.spawn(async move {
		let (stream, _) = tcp.accept().await.expect("the provider dials");
		let socket = tokio_tungstenite::accept_async(stream).await.expect("handshake");
		let _ = hung_up.await;
		drop(socket);
	});
	let (listener, _messages, closed) = Collector::new();
	let _connection = rpc_provider(url).connect(NODE_CHAIN.to_vec(), listener).expect("connects");

	hang_up.send(()).expect("the node is waiting");

	let reason = closed.recv_timeout(Duration::from_secs(10)).expect("on_closed fires");
	assert!(matches!(reason, ChainCloseReason::StreamEnded));
}

#[test]
fn an_unreachable_node_is_a_connect_error() {
	// Bound and released, so nothing listens on the port.
	let port = std::net::TcpListener::bind("127.0.0.1:0")
		.and_then(|tcp| tcp.local_addr())
		.expect("a free port")
		.port();
	let (listener, _messages, _closed) = Collector::new();

	let error = rpc_provider(format!("ws://127.0.0.1:{port}"))
		.connect(NODE_CHAIN.to_vec(), listener)
		.err()
		.expect("nothing answers on the port");

	assert!(matches!(error, ChainProviderError::Connect { .. }), "{error}");
}

/// A node URL can carry an API key in its path or query, and the error
/// reaches the host's logs.
#[test]
fn a_failed_handshake_names_the_node_without_its_path_or_query() {
	// Bound and released, so nothing listens on the port.
	let port = std::net::TcpListener::bind("127.0.0.1:0")
		.and_then(|tcp| tcp.local_addr())
		.expect("a free port")
		.port();
	let (listener, _messages, _closed) = Collector::new();

	let error = rpc_provider(format!("ws://127.0.0.1:{port}/rpc/PATHKEY?apikey=SECRET"))
		.connect(NODE_CHAIN.to_vec(), listener)
		.err()
		.expect("nothing answers on the port");

	let ChainProviderError::Connect { reason } = error else {
		panic!("expected a connect error, got {error:?}");
	};
	assert!(!reason.contains("SECRET"), "{reason}");
	assert!(!reason.contains("PATHKEY"), "{reason}");
	assert!(reason.contains(&format!("ws://127.0.0.1:{port}")), "{reason}");
}

#[test]
fn a_malformed_node_url_is_rejected_without_echoing_it() {
	let error = ChainProvider::with_rpc_nodes(vec![RpcNode {
		genesis_hash: NODE_CHAIN.to_vec(),
		url: "not a url ?key=SECRET".into(),
	}])
	.err()
	.expect("a malformed url must be rejected");

	let ChainProviderError::Connect { reason } = error else {
		panic!("expected a connect error, got {error:?}");
	};
	assert!(!reason.contains("SECRET"), "{reason}");
}

#[test]
fn a_node_with_a_genesis_hash_of_the_wrong_length_is_rejected() {
	let error = ChainProvider::with_rpc_nodes(vec![RpcNode {
		genesis_hash: vec![0; 31],
		url: "ws://127.0.0.1:1".into(),
	}])
	.err()
	.expect("a 31-byte genesis must be rejected");

	assert!(matches!(error, ChainProviderError::BadGenesis), "{error}");
}

/// The core calls a host's `chain_connect` from its tokio threads. Connecting
/// a remote node inline from there must come back as an error, not abort
/// the process.
#[test]
fn connecting_a_node_from_an_async_runtime_is_refused_rather_than_aborting() {
	let provider = rpc_provider("ws://127.0.0.1:1".into());
	let core = tokio::runtime::Runtime::new().expect("core runtime starts");

	let result = core.block_on(async {
		let (listener, _messages, _closed) = Collector::new();
		provider.connect(NODE_CHAIN.to_vec(), listener).map(|_| ())
	});

	let Err(ChainProviderError::Connect { reason }) = result else {
		panic!("expected a refused connect, got {result:?}");
	};
	assert!(reason.contains("another thread"), "{reason}");
}

/// A host that chose RPC must never find itself syncing a chain on the light
/// client because it asked for one it did not register.
#[test]
fn an_rpc_provider_refuses_a_catalog_chain_it_was_not_given() {
	let provider = rpc_provider("ws://127.0.0.1:1".into());
	let (listener, _messages, _closed) = Collector::new();

	let error = provider
		.connect(catalog_relay(), listener)
		.err()
		.expect("an unregistered chain must be refused");

	assert!(matches!(error, ChainProviderError::Connect { .. }), "{error}");
	assert!(!provider.inner.is_connected(genesis_from(catalog_relay()).expect("32 bytes")));
}

/// A call a [`RecordingStore`] received, with every argument.
#[derive(Debug, PartialEq)]
enum StoreCall {
	Load { genesis_hash: [u8; 32], stack: Option<String> },
	Save { genesis_hash: [u8; 32], blob: String, stack: Option<String> },
}

/// Foreign storage stand-in. The real one lives in Swift or Kotlin, so
/// this exercises the same trait the bindings implement.
/// Each call is recorded, and a load answers a blob no stack stored.
struct RecordingStore {
	calls: Mutex<Vec<StoreCall>>,
	failure: Option<String>,
}

impl RecordingStore {
	fn new(failure: Option<String>) -> Arc<Self> {
		Arc::new(Self { calls: Mutex::new(Vec::new()), failure })
	}

	fn answer(&self) -> Result<(), StorageClientError> {
		match &self.failure {
			Some(reason) => Err(StorageClientError::new(reason)),
			None => Ok(()),
		}
	}

	fn calls(&self) -> std::sync::MutexGuard<'_, Vec<StoreCall>> {
		self.calls.lock().expect("not poisoned")
	}

	fn loads(&self) -> usize {
		self.calls()
			.iter()
			.filter(|call| matches!(call, StoreCall::Load { .. }))
			.count()
	}
}

#[async_trait::async_trait]
impl StorageClient for RecordingStore {
	async fn load(
		&self,
		genesis_hash: [u8; 32],
		stack: Option<String>,
	) -> Result<Option<String>, StorageClientError> {
		self.calls().push(StoreCall::Load { genesis_hash, stack });
		self.answer().map(|()| Some("blob".to_owned()))
	}

	async fn save(
		&self,
		genesis_hash: [u8; 32],
		blob: String,
		stack: Option<String>,
	) -> Result<(), StorageClientError> {
		self.calls().push(StoreCall::Save { genesis_hash, blob, stack });
		self.answer()
	}
}

#[test]
fn a_wrong_length_genesis_is_rejected_before_storage_is_asked() {
	// The check has to happen on this side: a host that got handed 31 bytes
	// would key its storage by them and answer a blob for a chain that has
	// no such hash.
	let store = RecordingStore::new(None);
	let provider = ChainProvider::with_storage(store.clone());

	for outcome in [
		block_on(provider.load_database(vec![0u8; 31])),
		block_on(provider.save_database(vec![0u8; 33])),
	] {
		std::assert_matches!(outcome, Err(ChainProviderError::BadGenesis), "got {outcome:?}");
	}
	assert!(store.calls().is_empty());
}

#[test]
fn an_undeclared_storage_error_converts_and_is_bounded() {
	let thrown = format!("HEAD{}", "\u{1f600}".repeat(CLOSE_REASON_MAX_CHARS * 2));
	let StorageClientError::Failed { reason } =
		StorageClientError::from(uniffi::UnexpectedUniFFICallbackError::new(thrown));

	assert_eq!(reason.chars().count(), CLOSE_REASON_MAX_CHARS);
	assert!(reason.starts_with("HEAD"), "the bound keeps the head");
}

/// smoldot stops a chain when its last connection closes, so a host that
/// reconnects later, say on returning from background, must get the stored
/// state again rather than a warp sync from the checkpoint.
#[test]
fn each_connect_to_a_stopped_chain_reads_the_store() {
	let store = RecordingStore::new(None);
	let provider = ChainProvider::with_storage(store.clone());

	let mut loads_per_connect = Vec::new();
	for _ in 0..2 {
		let (listener, _messages, _closed) = Collector::new();
		let connection =
			provider.connect(catalog_relay(), listener).expect("the catalog relay connects");
		loads_per_connect.push(store.loads());
		connection.disconnect();
	}

	assert_eq!(loads_per_connect, vec![1, 2]);
}

/// A chain the light client is running cannot take a blob, so a second
/// connection to it reads nothing.
#[test]
fn a_connect_to_a_running_chain_reads_nothing() {
	let store = RecordingStore::new(None);
	let provider = ChainProvider::with_storage(store.clone());

	let (first, _first_messages, _first_closed) = Collector::new();
	let (second, _second_messages, _second_closed) = Collector::new();
	let _first = provider.connect(catalog_relay(), first).expect("connects");
	let _second = provider.connect(catalog_relay(), second).expect("connects");

	assert_eq!(store.loads(), 1);
}

/// A store that fails costs the warm start, not the connection.
#[test]
fn a_failing_store_still_connects() {
	let provider =
		ChainProvider::with_storage(RecordingStore::new(Some("disk unavailable".into())));
	let (listener, _messages, _closed) = Collector::new();

	provider.connect(catalog_relay(), listener).expect("the chain connects cold");
}

/// `connect` blocks its calling thread while the store is read, so a store
/// that waits on that thread never answers. The connect must give up on it
/// rather than block forever.
#[test]
fn a_store_that_never_answers_delays_the_connect_instead_of_blocking_it() {
	struct SilentStore;

	#[async_trait::async_trait]
	impl StorageClient for SilentStore {
		async fn load(
			&self,
			_genesis_hash: [u8; 32],
			_stack: Option<String>,
		) -> Result<Option<String>, StorageClientError> {
			futures::future::pending().await
		}

		async fn save(
			&self,
			_genesis_hash: [u8; 32],
			_blob: String,
			_stack: Option<String>,
		) -> Result<(), StorageClientError> {
			futures::future::pending().await
		}
	}

	let provider = ChainProvider::with_storage(Arc::new(SilentStore));
	let (listener, _messages, _closed) = Collector::new();

	let (done, finished) = channel();
	std::thread::spawn(move || {
		let _ = done.send(provider.connect(catalog_relay(), listener).map(|_| ()));
	});

	finished
		.recv_timeout(Duration::from_secs(30))
		.expect("connect returns once the store deadline passes")
		.expect("the chain connects cold");
}

/// Foreign lifecycle listener stand-in.
struct LifecycleCollector {
	states: Sender<ChainLifecycle>,
	ended: Sender<()>,
}

impl ChainLifecycleListener for LifecycleCollector {
	fn on_lifecycle(&self, state: ChainLifecycle) -> Result<(), ChainProviderError> {
		let _ = self.states.send(state);
		Ok(())
	}

	fn on_ended(&self) -> Result<(), ChainProviderError> {
		let _ = self.ended.send(());
		Ok(())
	}
}

/// A host shows sync progress from the first state on, and must be told
/// when the watch it stopped has actually ended.
#[test]
fn a_lifecycle_watch_reports_the_current_state_and_ends_when_stopped() {
	let provider = ChainProvider::new();
	let (listener, _messages, _closed) = Collector::new();
	let _connection = provider
		.connect(catalog_relay(), listener)
		.expect("the catalog resolves its own relay genesis");

	let (states, state_rx) = channel();
	let (ended, ended_rx) = channel();
	let watch = provider
		.watch_lifecycle(catalog_relay(), Arc::new(LifecycleCollector { states, ended }))
		.expect("a connected chain can be watched");
	state_rx
		.recv_timeout(Duration::from_secs(30))
		.expect("the current state is delivered first");

	watch.stop();
	ended_rx
		.recv_timeout(Duration::from_secs(30))
		.expect("stopping the watch fires on_ended");
}

/// Nothing runs a chain nobody connected to, so there is nothing to watch.
#[test]
fn watching_a_chain_nothing_is_connected_to_fails() {
	let (states, _state_rx) = channel();
	let (ended, _ended_rx) = channel();
	let error = ChainProvider::new()
		.watch_lifecycle(catalog_relay(), Arc::new(LifecycleCollector { states, ended }))
		.err()
		.expect("an unconnected chain has no lifecycle");
	std::assert_matches!(
		error,
		ChainProviderError::NotRunning { genesis_hash } if genesis_hash == catalog_relay()
	);
}

/// Foreign metrics listener stand-in.
struct MetricsCollector {
	readings: Sender<ChainMetrics>,
	ended: Sender<()>,
}

impl ChainMetricsListener for MetricsCollector {
	fn on_metrics(&self, metrics: ChainMetrics) -> Result<(), ChainProviderError> {
		let _ = self.readings.send(metrics);
		Ok(())
	}

	fn on_ended(&self) -> Result<(), ChainProviderError> {
		let _ = self.ended.send(());
		Ok(())
	}
}

/// A host reads metrics only while the chain runs: the first reading comes
/// at once, and the watch ends when the chain does rather than holding it.
#[test]
fn a_metrics_watch_reports_at_once_and_ends_with_the_chain() {
	let provider = ChainProvider::new();
	let (listener, _messages, _closed) = Collector::new();
	let connection = provider
		.connect(catalog_relay(), listener)
		.expect("the catalog resolves its own relay genesis");

	let (readings, reading_rx) = channel();
	let (ended, ended_rx) = channel();
	let _watch = provider
		.watch_metrics(catalog_relay(), 1000, Arc::new(MetricsCollector { readings, ended }))
		.expect("a connected chain can be watched");
	let reading = reading_rx
		.recv_timeout(Duration::from_secs(30))
		.expect("the first reading is delivered at once");
	assert!(!reading.metrics.is_empty(), "smoldot reports its metrics");

	connection.disconnect();
	ended_rx
		.recv_timeout(Duration::from_secs(30))
		.expect("the chain stopping fires on_ended");
}

#[test]
fn watching_the_metrics_of_a_chain_nothing_is_connected_to_fails() {
	let (readings, _reading_rx) = channel();
	let (ended, _ended_rx) = channel();
	let error = ChainProvider::new()
		.watch_metrics(catalog_relay(), 1000, Arc::new(MetricsCollector { readings, ended }))
		.err()
		.expect("an unconnected chain has no metrics");
	std::assert_matches!(
		error,
		ChainProviderError::NotRunning { genesis_hash } if genesis_hash == catalog_relay()
	);
}

/// A host at the connection cap stops a metrics watch to make room, and can
/// connect as soon as `on_ended` tells it the watch is gone.
#[test]
fn a_stopped_metrics_watch_frees_its_slot_by_on_ended() {
	// The light client's connection cap, which the READMEs document.
	const SLOTS: usize = 32;
	let provider = ChainProvider::new();
	let held: Vec<_> = (1..SLOTS)
		.map(|_| {
			let (listener, _messages, _closed) = Collector::new();
			provider.connect(catalog_relay(), listener).expect("connect under the cap")
		})
		.collect();
	let (readings, _reading_rx) = channel();
	let (ended, ended_rx) = channel();
	let watch = provider
		.watch_metrics(catalog_relay(), 1000, Arc::new(MetricsCollector { readings, ended }))
		.expect("the last slot is free");

	watch.stop();
	ended_rx.recv_timeout(Duration::from_secs(30)).expect("stopping fires on_ended");
	let (listener, _messages, _closed) = Collector::new();
	provider
		.connect(catalog_relay(), listener)
		.expect("the stopped watch freed its slot");
	drop(held);
}

/// A host that computes an interval of zero gets an error it can handle, not a
/// watch that reads back to back.
#[test]
fn a_zero_metrics_interval_is_refused() {
	let (readings, _reading_rx) = channel();
	let (ended, _ended_rx) = channel();
	let error = ChainProvider::new()
		.watch_metrics(catalog_relay(), 0, Arc::new(MetricsCollector { readings, ended }))
		.err()
		.expect("a zero interval is refused");
	std::assert_matches!(error, ChainProviderError::IntervalOutOfRange);
}

#[test]
fn a_genesis_hash_outside_the_catalog_is_rejected() {
	let (listener, _messages, _closed) = Collector::new();
	let error = ChainProvider::new()
		.connect(vec![0xab; 32], listener)
		.err()
		.expect("an unbundled genesis must be rejected");
	let ChainProviderError::Connect { reason } = error else {
		panic!("expected a Connect error");
	};
	assert!(reason.contains(&"ab".repeat(32)), "unexpected: {reason}");
}

/// The whole foreign contract end to end: connect by catalog genesis, send a
/// request, receive it on the listener, and see `on_closed` after
/// `disconnect()`.
#[test]
fn a_catalog_chain_answers_on_the_listener_and_closes() {
	let (listener, messages, closed) = Collector::new();
	let connection = ChainProvider::new()
		.connect(catalog_relay(), listener)
		.expect("the catalog resolves its own relay genesis");

	connection.send(
		r#"{"jsonrpc":"2.0","id":1,"method":"chainSpec_v1_chainName","params":[]}"#.to_owned(),
	);
	let response = messages
		.recv_timeout(Duration::from_secs(30))
		.expect("smoldot answers spec-local queries without a network");
	assert!(response.contains("Paseo"), "unexpected: {response}");

	connection.disconnect();
	closed
		.recv_timeout(Duration::from_secs(30))
		.expect("disconnecting ends the stream and fires on_closed");
}

/// A native host fetches each spec itself, so a wrong one has to come back
/// naming its chain, and a spec that arrives late has to bring its chain up on
/// the provider the host already holds.
#[test]
fn a_stack_provider_checks_its_specs_and_takes_one_later() {
	use crate::test_stack::{PEOPLE_SPEC, RELAY_SPEC, STACK_LINK, descriptor_bytes, genesis};

	let link = STACK_LINK.to_owned();
	let descriptor = descriptor_bytes("one");
	let (relay, people) = (genesis(RELAY_SPEC).to_vec(), genesis(PEOPLE_SPEC).to_vec());
	let spec = |genesis_hash: &Vec<u8>, spec: &str| LightSpec {
		genesis_hash: genesis_hash.clone(),
		spec: spec.as_bytes().to_vec(),
	};

	let listed = stack_light_specs(link.clone(), descriptor.clone()).expect("the link opens");
	assert_eq!(
		listed.iter().map(|listed| listed.genesis_hash.to_vec()).collect::<Vec<_>>()[..2],
		[relay.clone(), people.clone()],
		"a host reads what to fetch from the binding"
	);

	let refused =
		ChainProvider::for_stack(link.clone(), descriptor.clone(), vec![spec(&relay, PEOPLE_SPEC)])
			.err()
			.expect("People's spec is not the relay's");
	std::assert_matches!(
		&refused, ChainProviderError::LightSpec { genesis_hash, reason }
		if *genesis_hash == relay && reason.contains("Relay"),
		"got {refused:?}"
	);

	let provider = ChainProvider::for_stack(link, descriptor, vec![spec(&relay, RELAY_SPEC)])
		.expect("the relay's spec matches the descriptor");
	let (listener, _messages, _closed) = Collector::new();
	assert!(
		matches!(
			provider.connect(people.clone(), listener.clone()),
			Err(ChainProviderError::Connect { .. })
		),
		"People has no spec yet"
	);
	provider
		.add_light_spec(people.clone(), PEOPLE_SPEC.as_bytes().to_vec())
		.expect("the spec matches the descriptor");
	provider
		.connect(people, listener)
		.expect("People syncs through the stack's relay");
}

/// A native store keeps a blob per stack, so every call through the bindings
/// has to name the provider's stack, and a save has to hand over the blob in
/// its own argument, sealed under the stack's header.
#[test]
fn a_stack_provider_names_its_stack_to_the_store() {
	use crate::test_stack::{RELAY_SPEC, STACK_ID, STACK_LINK, descriptor_bytes, genesis};

	let relay = genesis(RELAY_SPEC);
	let store = RecordingStore::new(None);
	let provider = ChainProvider::for_stack_with_storage(
		STACK_LINK.to_owned(),
		descriptor_bytes("one"),
		vec![LightSpec { genesis_hash: relay.to_vec(), spec: RELAY_SPEC.as_bytes().to_vec() }],
		store.clone(),
	)
	.expect("the relay's spec matches the descriptor");

	assert!(
		!block_on(provider.load_database(relay.to_vec())).expect("the store answers"),
		"a blob no stack stored is not this stack's"
	);
	let (listener, _messages, _closed) = Collector::new();
	let _connection = provider.connect(relay.to_vec(), listener).expect("the relay runs");
	assert!(block_on(provider.save_database(relay.to_vec())).expect("the store accepts it"));

	let calls = store.calls();
	let named: Vec<_> = calls
		.iter()
		.map(|call| match call {
			StoreCall::Load { genesis_hash, stack } |
			StoreCall::Save { genesis_hash, stack, .. } => (*genesis_hash, stack.clone()),
		})
		.collect();
	assert_eq!(named, vec![(relay, Some(STACK_ID.to_owned())); calls.len()]);
	let Some(StoreCall::Save { blob, .. }) = calls.last() else {
		panic!("the snapshot was not saved: {calls:?}");
	};
	assert!(
		crate::storage::Header { stack: STACK_ID, generation: "one" }
			.unseal(blob.clone())
			.is_some(),
		"the stack's provider reads back what it saved"
	);
}
