use std::sync::{
	Arc, Mutex,
	atomic::{AtomicUsize, Ordering},
};

use futures::{
	FutureExt,
	channel::{mpsc, oneshot},
	future::BoxFuture,
	stream::{BoxStream, StreamExt},
};
use serde_json::json;

use futures::executor::{block_on, block_on_stream};

use super::{
	LIVE_WAIT, LivePeopleStatements, StatementStoreRpc, StatementStoreRpcClientError,
	StatementSubmitError,
};
use crate::{
	Spawner,
	chain_runtime::{
		ChainRuntime, GenesisHashes, RuntimeChainProvider, RuntimeFailure, RuntimeFailureKind,
	},
	host_logic::statement_store::{
		MAX_MATCH_ALL_TOPICS, NewStatements, SUBMIT_STATEMENT_METHOD, StatementStoreApi,
		StatementWatchError, TopicFilter, hex_topic,
	},
	platform::JsonRpcConnection,
	test_support::{
		ANSWER_WAIT, HeardAnswers, StubPlatform, finish, statement_page_frame, subscribe_ack_frame,
		wait_until,
	},
};

const PEOPLE_GENESIS: [u8; 32] = [0x11; 32];

/// What one People-chain connection does with the requests it receives.
#[derive(Clone, Copy)]
enum Upstream {
	/// Closes as soon as a request arrives.
	Drops,
	/// Answers every submission with this status.
	Answers(&'static str),
	/// Answers every submission with a JSON-RPC error carrying this message.
	Fails(&'static str),
	/// The light provider could not establish verified capacity.
	UnknownAllowance,
	/// The light provider handed the statement to its peers.
	Broadcasts,
	/// The light provider could not establish verified capacity for the
	/// chain's first submission, and handed every later one to its peers.
	BroadcastsOnceCapacityIsRead,
}

/// Chain whose n-th connection behaves as the n-th scripted [`Upstream`],
/// the last one repeating.
struct PeopleChain {
	upstreams: Vec<Upstream>,
	connects: AtomicUsize,
	requests: Arc<AtomicUsize>,
}

impl PeopleChain {
	fn new(upstreams: Vec<Upstream>) -> Arc<Self> {
		Arc::new(Self { upstreams, connects: AtomicUsize::new(0), requests: Arc::default() })
	}

	fn connects(&self) -> usize {
		self.connects.load(Ordering::SeqCst)
	}

	fn requests(&self) -> usize {
		self.requests.load(Ordering::SeqCst)
	}
}

#[async_trait::async_trait]
impl RuntimeChainProvider for PeopleChain {
	async fn connect(
		&self,
		_genesis_hash: Vec<u8>,
	) -> Result<Arc<dyn JsonRpcConnection>, RuntimeFailure> {
		let earlier_connects = self.connects.fetch_add(1, Ordering::SeqCst);
		let upstream = self.upstreams[earlier_connects.min(self.upstreams.len() - 1)];
		let (sender, receiver) = mpsc::unbounded();
		Ok(Arc::new(PeopleChainConnection {
			upstream,
			requests: self.requests.clone(),
			sender: Mutex::new(Some(sender)),
			receiver: Mutex::new(Some(receiver)),
		}))
	}
}

struct PeopleChainConnection {
	upstream: Upstream,
	requests: Arc<AtomicUsize>,
	sender: Mutex<Option<mpsc::UnboundedSender<String>>>,
	receiver: Mutex<Option<mpsc::UnboundedReceiver<String>>>,
}

impl JsonRpcConnection for PeopleChainConnection {
	fn send(&self, request: String) {
		let earlier_requests = self.requests.fetch_add(1, Ordering::SeqCst);
		let mut sender = self.sender.lock().unwrap();
		let request: serde_json::Value = serde_json::from_str(&request).unwrap();
		let upstream = match self.upstream {
			Upstream::BroadcastsOnceCapacityIsRead if earlier_requests == 0 => {
				Upstream::UnknownAllowance
			},
			Upstream::BroadcastsOnceCapacityIsRead => Upstream::Broadcasts,
			upstream => upstream,
		};
		let response = match upstream {
			Upstream::Drops => {
				sender.take();
				return;
			},
			Upstream::Answers(status) => json!({
				"jsonrpc": "2.0",
				"id": request["id"],
				"result": { "status": status, "reason": "noAllowance" },
			}),
			Upstream::Fails(message) => json!({
				"jsonrpc": "2.0",
				"id": request["id"],
				"error": { "code": -32602, "message": message },
			}),
			Upstream::UnknownAllowance => json!({
				"jsonrpc": "2.0",
				"id": request["id"],
				"result": { "status": "unknown", "reason": "allowanceUnavailable" },
			}),
			Upstream::Broadcasts => json!({
				"jsonrpc": "2.0",
				"id": request["id"],
				"result": { "status": "new", "retention": "unverified" },
			}),
			Upstream::BroadcastsOnceCapacityIsRead => {
				unreachable!("resolved to one of the two answers above")
			},
		};
		if let Some(sender) = sender.as_ref() {
			let _ = sender.unbounded_send(response.to_string());
		}
	}

	fn responses(&self) -> BoxStream<'static, String> {
		self.receiver.lock().unwrap().take().unwrap().boxed()
	}

	fn close(&self) {
		self.sender.lock().unwrap().take();
	}
}

fn statement_store(chain: &Arc<PeopleChain>) -> StatementStoreRpc {
	StatementStoreRpc::new(
		Arc::new(StubPlatform::default()),
		ChainRuntime::new(chain.clone(), Spawner::for_test()),
		PEOPLE_GENESIS,
		Spawner::for_test(),
	)
}

/// A product sends one statement per chat message, so a connection per
/// submit puts a WebSocket handshake in front of every message.
#[test]
fn consecutive_submits_share_one_connection() {
	let chain = PeopleChain::new(vec![Upstream::Answers("new")]);
	let statement_store = statement_store(&chain);

	futures::executor::block_on(async {
		statement_store.submit(&[1], "first").await.unwrap();
		statement_store.submit(&[2], "second").await.unwrap();
	});

	assert_eq!(chain.connects(), 1);
}

#[test]
fn a_later_submit_reconnects_after_a_dropped_connection() {
	let chain = PeopleChain::new(vec![Upstream::Drops, Upstream::Answers("new")]);
	let statement_store = statement_store(&chain);

	let (first, second) = futures::executor::block_on(async {
		let first = statement_store.submit(&[1], "first").await;
		let second = statement_store.submit(&[2], "second").await;
		(first, second)
	});

	assert_eq!((first.is_err(), second, chain.connects(), chain.requests()), (true, Ok(()), 2, 2));
}

/// A rejection is the store's answer, not a transport failure. Resending
/// the statement would only repeat the rejection.
#[test]
fn a_rejected_submit_is_not_resent() {
	let chain = PeopleChain::new(vec![Upstream::Answers("rejected")]);
	let statement_store = statement_store(&chain);

	let result = futures::executor::block_on(statement_store.submit(&[1], "submit"));

	assert_eq!((result.is_err(), chain.requests()), (true, 1));
}

#[test]
fn an_unverified_allowance_is_not_success_or_an_allocation_request() {
	let chain = PeopleChain::new(vec![Upstream::UnknownAllowance]);
	let store = statement_store(&chain);
	let result = block_on(store.submit_sso(&[1], "submit"));
	assert_eq!(
		(result, chain.requests()),
		(
			Err(StatementSubmitError::Rejected(json!({
				"status": "unknown", "reason": "allowanceUnavailable"
			}))),
			1
		)
	);
}

/// A node answers for its own store. The light provider only hands the
/// statement to its peers, so its acceptance is no store's verdict.
#[test]
fn a_submit_reports_whether_a_store_or_only_the_network_took_the_statement() {
	use truapi::latest::RemoteStatementStoreSubmitResponse as Verdict;

	for (upstream, verdict) in [
		(Upstream::Answers("new"), Verdict::Stored),
		(Upstream::Answers("known"), Verdict::Stored),
		(Upstream::Broadcasts, Verdict::Broadcast),
	] {
		let chain = PeopleChain::new(vec![upstream]);
		let store = statement_store(&chain);
		let result = block_on(store.submit_reporting(&[1], "submit"));
		assert_eq!((result, chain.requests()), (Ok(verdict), 1));
	}
}

/// A statement nobody waits on still has its answer read: a light client that
/// could not read the signer's allowance broadcast nothing, so the statement
/// is sent again.
#[test]
fn a_statement_nobody_waits_on_is_sent_again_while_it_reached_nobody() {
	let chain = PeopleChain::new(vec![Upstream::BroadcastsOnceCapacityIsRead]);
	let store = statement_store(&chain);

	let result = block_on(store.submit_until_sent(&[1], "submit"));

	assert_eq!((result, chain.requests()), (Ok(()), 2));
}

/// A rejection is final, so the statement is not sent again.
#[test]
fn a_statement_nobody_waits_on_is_not_sent_again_once_rejected() {
	let chain = PeopleChain::new(vec![Upstream::Answers("rejected")]);
	let store = statement_store(&chain);

	let result = block_on(store.submit_until_sent(&[1], "submit"));

	assert_eq!((result.is_err_and(|error| error.is_no_allowance()), chain.requests()), (true, 1));
}

#[test]
fn remote_node_acceptance_and_rejection_need_no_additional_rpc() {
	for status in ["new", "known", "rejected"] {
		let chain = PeopleChain::new(vec![Upstream::Answers(status)]);
		let store = statement_store(&chain);
		let result = block_on(store.submit(&[1], "submit"));
		assert_eq!((result.is_ok(), chain.requests()), (status != "rejected", 1));
		if status == "rejected" {
			assert!(result.unwrap_err().is_no_allowance());
		}
	}
}

#[test]
fn an_sso_submit_reports_a_dropped_connection() {
	let chain = PeopleChain::new(vec![Upstream::Drops, Upstream::Answers("new")]);
	let statement_store = statement_store(&chain);

	let result = futures::executor::block_on(statement_store.submit_sso(&[1], "sso"));

	assert_eq!(
		(result.is_err_and(|error| error.is_unreachable()), chain.connects(), chain.requests()),
		(true, 1, 1)
	);
}

/// A JSON-RPC error is an answer, so it must not read as an unreachable chain.
#[test]
fn a_node_error_is_not_reported_as_unreachable() {
	let chain = PeopleChain::new(vec![Upstream::Fails("invalid statement encoding")]);
	let statement_store = statement_store(&chain);

	let result = futures::executor::block_on(statement_store.submit_sso(&[1], "sso"));

	std::assert_matches!(
		result,
		Err(StatementSubmitError::Chain(failure))
			if failure.kind() == RuntimeFailureKind::HostFailure
	);
}

/// A light client reports a statement that reached no peer as a node error.
/// Nothing reached the chain, so a signing host has to send it again.
#[test]
fn a_statement_that_reached_no_peer_is_reported_as_unreachable() {
	let chain = PeopleChain::new(vec![Upstream::Fails(NO_PEERS)]);
	let statement_store = statement_store(&chain);

	let result = futures::executor::block_on(statement_store.submit_sso(&[1], "sso"));

	assert!(result.is_err_and(|error| error.is_unreachable()));
}

#[test]
fn identifies_no_allowance_submit_rejections() {
	let rejected =
		|reason| StatementSubmitError::Rejected(json!({ "status": "rejected", "reason": reason }));
	assert_eq!(
		(rejected("noAllowance").is_no_allowance(), rejected("badProof").is_no_allowance()),
		(true, false)
	);
}

/// smoldot's two messages for a statement that reached no peer.
const NO_PEERS: &str = "Statement store error: No connected peers to broadcast the statement to";
const NO_PEER_ACCEPTED: &str =
	"Statement store error: none of the 3 connected peers accepted the statement";

/// Only a statement that reached no peer is resent. Other rejections,
/// such as a bad proof, would fail again.
#[test]
fn only_a_statement_that_reached_no_peer_is_unsent() {
	let node_error = |reason: &str| {
		StatementSubmitError::Chain(RuntimeFailure::host_failure(SUBMIT_STATEMENT_METHOD, reason))
	};
	let failures = [
		node_error(NO_PEERS),
		node_error(NO_PEER_ACCEPTED),
		StatementSubmitError::Rejected(json!({ "status": "rejected", "reason": "badProof" })),
	];

	let unsent: Vec<bool> = failures.iter().map(StatementSubmitError::was_not_broadcast).collect();

	assert_eq!(unsent, vec![true, true, false]);
}

#[test]
fn only_unverified_capacity_is_classified_as_unsent() {
	for (status, reason, unsent) in [
		("unknown", "allowanceUnavailable", true),
		("rejected", "allowanceUnavailable", false),
		("unknown", "noAllowance", false),
		("unknown", "other", false),
	] {
		let error = StatementSubmitError::Rejected(json!({"status": status, "reason": reason}));
		assert_eq!((error.was_not_broadcast(), error.is_unreachable()), (unsent, unsent));
	}
}

/// A statement store whose subscription connection answers with `frames`.
fn watching_statement_store(frames: Vec<String>) -> (StatementStoreRpc, Arc<StubPlatform>) {
	let platform = Arc::new(StubPlatform { rpc_responses: frames, ..Default::default() });
	let chain = PeopleChain::new(vec![Upstream::Drops]);
	let statement_store = StatementStoreRpc::new(
		platform.clone(),
		ChainRuntime::new(chain, Spawner::for_test()),
		PEOPLE_GENESIS,
		Spawner::for_test(),
	);
	(statement_store, platform)
}

/// The watch subscribes with the filter it is given, and hands over the
/// stored statements as one batch before each new page.
#[test]
fn a_statement_watch_subscribes_with_its_filter_and_batches_the_backlog() {
	let (statement_store, platform) = watching_statement_store(vec![
		subscribe_ack_frame("truapi:1", "watch"),
		statement_page_frame("watch", vec![vec![1]], Some(1)),
		statement_page_frame("watch", vec![vec![2]], Some(0)),
		statement_page_frame("watch", vec![vec![3]], None),
	]);
	let filter = TopicFilter::MatchAll(vec![[7; 32]]);

	let batches = block_on(statement_store.start_statement_watch(filter)).unwrap();
	let batches = block_on_stream(batches).take(2).map(Result::unwrap).collect::<Vec<_>>();

	assert_eq!(batches, vec![vec![vec![1], vec![2]], vec![vec![3]]]);
	let sent = platform.sent_rpc.lock().unwrap();
	let request: serde_json::Value = serde_json::from_str(&sent[0]).unwrap();
	assert_eq!(request["params"][0], json!({ "matchAll": [hex_topic(&[7; 32])] }));
}

/// A page the node garbled is a failure the reader sees, not a page that
/// silently never arrived.
#[test]
fn a_malformed_page_ends_the_statement_watch_with_an_error() {
	let malformed = json!({
		"jsonrpc": "2.0",
		"method": "statement_subscribeStatement",
		"params": { "subscription": "watch", "result": { "event": "somethingElse" } },
	});
	let (statement_store, platform) = watching_statement_store(vec![
		subscribe_ack_frame("truapi:1", "watch"),
		malformed.to_string(),
		statement_page_frame("watch", vec![vec![1]], Some(0)),
	]);
	let filter = TopicFilter::MatchAny(vec![[7; 32]]);

	let batches = block_on(statement_store.start_statement_watch(filter)).unwrap();
	let mut batches = block_on_stream(batches);

	std::assert_matches!(batches.next(), Some(Err(StatementWatchError::MalformedPage(_))));
	assert!(batches.next().is_none());
	let sent = platform.sent_rpc.lock().unwrap();
	let request: serde_json::Value = serde_json::from_str(&sent[0]).unwrap();
	assert_eq!(request["params"][0], json!({ "matchAny": [hex_topic(&[7; 32])] }));
}

/// A filter the RPC would refuse fails before any connection opens.
#[test]
fn a_statement_watch_with_too_many_topics_does_not_start() {
	let (statement_store, platform) = watching_statement_store(vec![]);
	let topics = vec![[7; 32]; MAX_MATCH_ALL_TOPICS + 1];
	let filter = TopicFilter::MatchAll(topics);

	let started = block_on(statement_store.start_statement_watch(filter));

	assert!(matches!(started, Err(StatementWatchError::NotStarted(_))));
	assert_eq!(platform.chain_connects.lock().unwrap().len(), 0);
}

/// The live People chain answers a watch of a topic nobody uses with one
/// empty batch, which is what tells an inbox it caught up. Run with
/// `cargo test -p truapi --lib live_statement_watch -- --ignored`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the live Paseo People Next chain"]
async fn live_statement_watch_of_an_unused_topic_starts_with_one_empty_batch() {
	let statements = LivePeopleStatements::connect().await;
	let filter = TopicFilter::MatchAll(vec![rand::random()]);

	let mut batches = statements.start_statement_watch(filter).await.unwrap();
	let first = tokio::time::timeout(LIVE_WAIT, batches.next()).await;

	assert_eq!(first.unwrap().map(Result::unwrap), Some(vec![]));
}

fn statement_page(statements: &[u8], remaining: Option<u64>) -> Result<NewStatements, String> {
	let statements = statements.iter().map(|statement| vec![*statement]).collect();
	Ok(NewStatements { remote_subscription_id: "sub".to_string(), statements, remaining })
}

fn batches_of(pages: Vec<Result<NewStatements, String>>) -> Vec<Result<Vec<Vec<u8>>, String>> {
	block_on_stream(super::backlog_then_live_batches(futures::stream::iter(pages))).collect()
}

/// A product reading an inbox gets everything already there in one item,
/// then each new page as it arrives.
#[test]
fn the_backlog_is_one_batch_and_each_later_page_its_own() {
	let pages = vec![
		statement_page(&[1, 2], Some(1)),
		statement_page(&[3], Some(0)),
		statement_page(&[4], None),
		statement_page(&[5], None),
	];

	let expected = vec![Ok(vec![vec![1], vec![2], vec![3]]), Ok(vec![vec![4]]), Ok(vec![vec![5]])];
	assert_eq!(batches_of(pages), expected);
}

/// An empty topic still reports that the backlog is complete.
#[test]
fn an_empty_backlog_is_one_empty_batch() {
	let pages = vec![statement_page(&[], Some(0))];

	assert_eq!(batches_of(pages), vec![Ok(vec![])]);
}

/// The node may interleave new statements, which carry no `remaining`,
/// with the backlog pages.
#[test]
fn a_page_without_remaining_before_the_backlog_ends_joins_the_backlog() {
	let pages = vec![
		statement_page(&[1], Some(1)),
		statement_page(&[2], None),
		statement_page(&[3], Some(0)),
	];

	assert_eq!(batches_of(pages), vec![Ok(vec![vec![1], vec![2], vec![3]])]);
}

/// A failure must reach the reader, wherever it happens.
#[test]
fn errors_pass_on_before_and_after_the_backlog() {
	let failure = "transport".to_string();
	let pages = vec![
		statement_page(&[1], Some(1)),
		Err(failure.clone()),
		statement_page(&[2], Some(0)),
		Err(failure.clone()),
	];

	let expected = vec![Err(failure.clone()), Ok(vec![vec![1], vec![2]]), Err(failure)];
	assert_eq!(batches_of(pages), expected);
}

/// A statement store that opens its subscription connections with the genesis
/// check on, and what a test reads of it.
struct CheckedStore {
	statement_store: StatementStoreRpc,
	/// The People node the store's own connections reach.
	node: Arc<StubPlatform>,
	heard: Arc<HeardAnswers>,
	/// The chain behind the pooled connection.
	pooled: Arc<PeopleChain>,
}

/// A [`CheckedStore`] over a People node whose chain has `genesis`.
fn checked_statement_store(genesis: [u8; 32]) -> CheckedStore {
	let node = Arc::new(StubPlatform {
		rpc_responder: Some(Arc::new(move |request| {
			let request: serde_json::Value = serde_json::from_str(request).unwrap();
			let genesis = format!("0x{}", hex::encode(genesis));
			vec![json!({"jsonrpc": "2.0", "id": request["id"], "result": genesis}).to_string()]
		})),
		..Default::default()
	});
	let heard = Arc::<HeardAnswers>::default();
	let pooled = PeopleChain::new(vec![Upstream::Drops]);
	let statement_store = StatementStoreRpc::new(
		node.clone(),
		ChainRuntime::new(pooled.clone(), Spawner::for_test()).checking_genesis(heard.clone()),
		PEOPLE_GENESIS,
		Spawner::for_test(),
	);
	CheckedStore { statement_store, node, heard, pooled }
}

/// The check adds one request to every subscription connection. When People
/// gives the hash it was opened for, the store has to work as it does without
/// the check.
#[test]
fn a_subscription_connection_to_the_people_chain_is_handed_out() {
	let CheckedStore { statement_store, heard, .. } = checked_statement_store(PEOPLE_GENESIS);

	let client = finish(ANSWER_WAIT, statement_store.client("test"));

	assert!(client.is_ok(), "{:?}", client.err());
	assert_eq!(
		heard.heard(),
		vec![GenesisHashes { named: PEOPLE_GENESIS, answered: PEOPLE_GENESIS }]
	);
}

/// Statement subscriptions run on connections the store opens itself, apart
/// from the pooled one. A host that only listens, such as a paired one
/// waiting for a request, has nothing else on People, so a wiped People
/// chain has to be caught on these connections too.
#[test]
fn a_subscription_connection_to_a_wiped_people_chain_is_refused() {
	const WIPED_PEOPLE: [u8; 32] = [0x19; 32];
	let CheckedStore { statement_store, node: wiped_node, heard, pooled } =
		checked_statement_store(WIPED_PEOPLE);

	let refused = finish(ANSWER_WAIT, statement_store.client("test"))
		.expect_err("the wiped People chain is refused");

	let kind = match refused {
		StatementStoreRpcClientError::Chain(failure) => Some(failure.kind()),
		StatementStoreRpcClientError::Connect { .. } => None,
	};
	let asked: Vec<serde_json::Value> = wiped_node
		.sent_rpc
		.lock()
		.unwrap()
		.iter()
		.map(|request| serde_json::from_str::<serde_json::Value>(request).unwrap()["method"].take())
		.collect();
	assert_eq!(
		(kind, heard.heard(), asked, pooled.connects()),
		(
			Some(RuntimeFailureKind::HostFailure),
			vec![GenesisHashes { named: PEOPLE_GENESIS, answered: WIPED_PEOPLE }],
			vec![json!("chainSpec_v1_genesisHash")],
			0,
		)
	);
}

/// A browser host's `chainConnect` can settle after the caller that dialled
/// gave up, as a withdrawn SSO request does. The connection it hands over then
/// has nobody to close it, so the dial closes it itself.
#[test]
fn a_subscription_connection_handed_over_after_its_caller_went_is_closed() {
	let (hand_over, handover) = oneshot::channel();
	let node = Arc::new(StubPlatform {
		chain_connect_handover: Some(handover.shared()),
		..Default::default()
	});
	let statement_store = StatementStoreRpc::new(
		node.clone(),
		ChainRuntime::new(PeopleChain::new(vec![Upstream::Drops]), Spawner::for_test()),
		PEOPLE_GENESIS,
		Spawner::for_test(),
	);

	let mut client = Box::pin(statement_store.client("test"));
	let dialling = || {
		let handed_out = client.as_mut().now_or_never();
		assert!(handed_out.is_none(), "the connection is not handed out before the host hands it");
		node.chain_connects.lock().unwrap().len() == 1
	};
	wait_until(dialling, "the host dials");
	drop(client);
	let _ = hand_over.send(());
	let closed = || node.chain_closes.load(Ordering::SeqCst) == 1;

	wait_until(closed, "the connection handed over late is closed");
}

/// A caller withdrawn before the dial's task starts leaves nothing to dial
/// for, so the host is not asked for a People socket only to have it closed.
#[test]
fn a_dial_whose_caller_went_before_it_started_is_not_made() {
	let queued = Arc::new(Mutex::new(Vec::<BoxFuture<'static, ()>>::new()));
	let queue = queued.clone();
	let spawner = Spawner::with_test_scheduler(move |task| queue.lock().unwrap().push(task));
	let node = Arc::new(StubPlatform::default());
	let statement_store = StatementStoreRpc::new(
		node.clone(),
		ChainRuntime::new(PeopleChain::new(vec![Upstream::Drops]), Spawner::for_test()),
		PEOPLE_GENESIS,
		spawner,
	);

	let given_up = statement_store.client("test").now_or_never();
	let dial = queued.lock().unwrap().pop().expect("the dial waits for its task");
	block_on(dial);

	assert_eq!((given_up.is_none(), node.chain_connects.lock().unwrap().len()), (true, 0));
}
