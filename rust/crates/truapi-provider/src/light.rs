//! Embedded smoldot light-client backend.
//!
//! One smoldot [`Client`] is shared per provider and created lazily on the
//! first light-client connect: the native platform spawns an OS thread pool,
//! while the wasm platform schedules on the JS event loop and dials peers
//! over the browser's `WebSocket`. Each connect adds the chain again: smoldot
//! deduplicates identical chains internally while giving every add its own
//! [`ChainId`], request queue, and response stream, which yields natural
//! per-connection isolation. smoldot stops a chain once its last add is removed,
//! so [`keep_chains_running`](crate::EmbeddedChainProviderBuilder::keep_chains_running)
//! adds each chain once more on the client's own account and never removes it.
//!
//! Readiness: a connection holds back the requests it is sent until smoldot
//! first reports the chain as synced, then forwards them in the order they
//! arrived, except those in [`ANSWERED_BEFORE_SYNC`]. Held requests count against
//! [`MAX_UNDELIVERED_FRAMES`], so a chain that never syncs refuses work
//! instead of growing the queue.
//!
//! Warm-start snapshots: take one with
//! [`EmbeddedChainProvider::snapshot`](crate::EmbeddedChainProvider::snapshot),
//! persist the returned string, and feed it back on a later run through
//! [`EmbeddedChainProviderBuilder::database`](crate::EmbeddedChainProviderBuilder::database),
//! which seeds a chain whether it is connected directly or brought up behind
//! one of its parachains.
//!
//! Observability: on native targets smoldot logs through the `log` crate, and
//! `logging_native` installs a stderr sink for it when `TRUAPI_PROVIDER_LOG`
//! names a level. With that variable unset no logger is installed, leaving a
//! host free to route the output from smoldot into its own `tracing` subscriber with a
//! `log`->`tracing` bridge (e.g. `tracing_log::LogTracer`).

use core::{
	num::{NonZero, NonZeroUsize},
	sync::atomic::{AtomicUsize, Ordering},
	time::Duration,
};
use std::{
	collections::{HashMap, hash_map::Entry},
	sync::{Arc, Mutex, OnceLock},
};

use crate::platform::JsonRpcConnection;
use futures::{
	channel::{mpsc, oneshot},
	future,
	stream::{self, BoxStream, StreamExt},
};
use smoldot_light::{
	AddChainConfig, AddChainConfigJsonRpc, AddChainSuccess, ChainId, Client, HandleRpcError,
	JsonRpcResponses, StatementProtocolConfig,
	lifecycle_service::{Phase, Subscription},
};

use crate::{
	ChainMetrics,
	config::ChainSource,
	error::{ProviderError, synthetic_error_frame},
	metrics,
};

mod statement;

use statement::{Action, Admission};

/// How long a statement waits for its signer's allowance to be read before it
/// is answered as unverified.
const ALLOWANCE_READ_TIMEOUT: Duration = Duration::from_secs(15);

/// A chain spec whose bootnodes this target can actually dial.
///
/// Native smoldot declines `/wss`, so those bootnodes are rewritten to loopback
/// `/ws` tunnels (see [`crate::wss_tunnel`]). On wasm the browser's `WebSocket`
/// already speaks TLS, so the spec is used verbatim — which is why the same spec
/// works unmodified in a page.
fn dialable_spec(specification: &str) -> std::borrow::Cow<'_, str> {
	#[cfg(not(target_arch = "wasm32"))]
	{
		std::borrow::Cow::Owned(crate::wss_tunnel::tunnel_wss_bootnodes(specification))
	}
	#[cfg(target_arch = "wasm32")]
	{
		std::borrow::Cow::Borrowed(specification)
	}
}

/// The smoldot platform backing this target. Tests wrap it to collapse the
/// sync-mode decision deadline they would otherwise wait out offline; see
/// [`crate::light_platform_test`].
#[cfg(all(not(target_arch = "wasm32"), not(test)))]
type Platform = Arc<smoldot_light::platform::DefaultPlatform>;
#[cfg(all(not(target_arch = "wasm32"), test))]
type Platform = crate::light_platform_test::ShortDeadlinePlatform<
	Arc<smoldot_light::platform::DefaultPlatform>,
>;
#[cfg(target_arch = "wasm32")]
type Platform = crate::light_platform_web::SubxtPlatform;

/// `connection_types` limits the peers the browser platform dials.
#[cfg_attr(
	not(target_arch = "wasm32"),
	expect(unused_variables, reason = "only the browser platform filters peers")
)]
fn new_platform(connection_types: crate::connection_types::ConnectionTypes) -> Platform {
	#[cfg(not(target_arch = "wasm32"))]
	{
		// Before the client starts, or its first log lines are dropped.
		crate::logging_native::init_from_env();
		let platform = smoldot_light::platform::DefaultPlatform::new(
			env!("CARGO_PKG_NAME").into(),
			env!("CARGO_PKG_VERSION").into(),
		);
		#[cfg(test)]
		{
			crate::light_platform_test::ShortDeadlinePlatform::new(platform)
		}
		#[cfg(not(test))]
		{
			platform
		}
	}
	#[cfg(target_arch = "wasm32")]
	{
		crate::light_platform_web::SubxtPlatform::new(connection_types)
	}
}

/// Statement-store defaults mirroring smoldot's own example configuration.
const STATEMENT_MAX_SEEN: usize = 65_536;
const STATEMENT_FALSE_POSITIVE_RATE: f64 = 0.01;
const STATEMENT_AFFINITY_UPDATE_INTERVAL: Duration = Duration::from_secs(1);

/// Requests a [`MetricsReader`] declares it may have pending: reads of one
/// chain take turns.
const READER_MAX_PENDING_REQUESTS: NonZero<u32> = NonZero::new(1).expect("budget is non-zero");
/// Subscriptions a [`MetricsReader`] declares it may hold: it never subscribes.
const READER_MAX_SUBSCRIPTIONS: u32 = 0;

/// JSON-RPC queue budgets declared to smoldot when adding a chain.
///
/// smoldot stores these but does not enforce the pending cap: its request queue
/// is `async_channel::unbounded()` and `queue_rpc_request` only fails when that
/// channel is closed, so `TooManyPendingRequests` never fires for capacity. A
/// caller that sends without draining [`JsonRpcConnection::responses`] therefore
/// grows the queue without limit, because smoldot's response channel is bounded
/// and its service stalls once the consumer stops reading. The bound is applied
/// here instead, by [`MAX_UNDELIVERED_FRAMES`].
const MAX_PENDING_REQUESTS: u32 = 1024;
const MAX_SUBSCRIPTIONS: u32 = 1024;
/// Transactions a chain holds from submission until they are finalized or
/// dropped, matching smoldot's own default.
const MAX_PENDING_TRANSACTIONS: u32 = 64;

/// How many response frames may be waiting for the consumer before further
/// requests are refused, mirroring the bounded outbound buffer the WebSocket
/// backend uses.
///
/// Counts frames owed to the consumer, not requests in smoldot: each accepted
/// request and each synthesized error adds one, and every frame the consumer
/// takes removes one. Subscription notifications also decrement without a
/// matching request, so a subscription-heavy connection is allowed more than
/// this many requests in flight. That errs towards accepting traffic, and still
/// bounds the case this exists for, where nothing is drained at all.
const MAX_UNDELIVERED_FRAMES: usize = 1024;

/// Method prefixes smoldot answers before the chain is synced. The chain spec
/// is local, the lifecycle subscription is how a consumer watches the sync,
/// and the `sudo_unstable_` calls are answered from the client's own state.
/// Statements and Bitswap blocks are exchanged with peers without consulting
/// the chain. [`HELD_UNTIL_SYNC`] is the exception among them.
const ANSWERED_BEFORE_SYNC: [&str; 5] =
	["chainSpec_v1_", "lifecycle_unstable_", "sudo_unstable_", "statement_", "bitswap_"];

/// The statement method that waits for the chain to sync: a submission's
/// allowance is read from the chain's best block before it is broadcast, and a
/// head that has not caught up misses an allowance granted since.
const HELD_UNTIL_SYNC: &str = "statement_submit";

/// How many connections the shared client may hold at once.
///
/// Every one of them costs an `add_chain` with its own request queue and
/// response stream, a [`MAX_UNDELIVERED_FRAMES`] channel, and, on the FFI path,
/// a pump thread's stack. smoldot shares the sync state behind chains that are
/// identical, but each connect still pays its own copy of all of that, and none
/// of it is visible to the consumer holding the connections.
///
/// This is a backstop against a consumer that leaks them, not a budget to
/// tune. The bundled catalog resolves eight chains, so a consumer that keeps
/// one connection per chain stays well under it.
const MAX_CONNECTIONS: usize = 32;

struct LightInner {
	client: Client<Platform, ()>,
	/// Every chain this client is running, refcounted by what holds it: one
	/// reference per connection, plus one per parachain connection that named
	/// it as a relay. A chain is present here exactly while smoldot is running
	/// it, which decides whether a stored blob can still be consumed and whether
	/// there is anything to snapshot.
	added: HashMap<[u8; 32], AddedChain>,
	/// Live host connections, bounded by [`MAX_CONNECTIONS`]. Counted here rather
	/// than summed over `added`, whose refcounts a parachain connection raises
	/// twice: once on its own chain and once on the relay it borrows.
	connections: usize,
}

/// A chain the client is running and how many things hold it.
#[derive(Default)]
struct AddedChain {
	/// The add this crate made on its own account, JSON-RPC disabled: a relay
	/// behind a parachain, or a chain kept running. Removed here when the last
	/// holder goes. `None` while only connections hold the chain, since each
	/// removes its own add.
	implicit_id: Option<ChainId>,
	/// The ids smoldot gave each live connection to this chain. Any of them,
	/// like `implicit_id`, reports the lifecycle of the chain.
	connection_ids: Vec<ChainId>,
	/// What [`LightState::read_metrics`] reads through, added on the first read
	/// and removed with the chain's last holder. It does not count in
	/// `refcount`, nor against [`MAX_CONNECTIONS`]: a chain has at most one.
	metrics_reader: Option<Arc<MetricsReader>>,
	refcount: usize,
}

/// Lazily-started shared smoldot client owned by a provider.
pub struct LightState {
	inner: OnceLock<Arc<Mutex<LightInner>>>,
	/// Handed to [`new_platform`] when the client starts.
	connection_types: crate::connection_types::ConnectionTypes,
	/// Whether a chain keeps running after its last connection closes; see
	/// [`keep_running`].
	keep_running: bool,
}

impl LightState {
	/// A client that starts on the first connect.
	pub fn new(
		connection_types: crate::connection_types::ConnectionTypes,
		keep_running: bool,
	) -> Self {
		LightState { inner: OnceLock::new(), connection_types, keep_running }
	}

	fn inner(&self) -> &Arc<Mutex<LightInner>> {
		self.inner.get_or_init(|| {
			Arc::new(Mutex::new(LightInner {
				client: Client::new(new_platform(self.connection_types)),
				added: HashMap::new(),
				connections: 0,
			}))
		})
	}

	/// Number of implicit relay chains currently held.
	#[cfg(test)]
	pub fn relay_count(&self) -> usize {
		self.inner()
			.lock()
			.expect("light client mutex poisoned")
			.added
			.values()
			.filter(|chain| chain.implicit_id.is_some())
			.count()
	}

	/// Whether the client is running the chain with this genesis hash, whether
	/// a connection asked for it or a parachain brought it up as its relay.
	///
	/// Answered from the bookkeeping the client keeps rather than from a count of
	/// handed-out connections, because a relay behind a parachain has no
	/// connection and is exactly the chain a stored blob most needs to cover.
	pub fn is_added(&self, genesis_hash: [u8; 32]) -> bool {
		self.inner.get().is_some_and(|inner| {
			inner
				.lock()
				.expect("light client mutex poisoned")
				.added
				.contains_key(&genesis_hash)
		})
	}

	/// Subscribe to the lifecycle of the chain with this genesis hash, or
	/// `None` when the client is not running it.
	///
	/// The subscription outlives the id it was taken through: it ends only
	/// when smoldot stops running the chain.
	pub fn lifecycle(&self, genesis_hash: [u8; 32]) -> Option<Subscription> {
		let guard = self.inner.get()?.lock().expect("light client mutex poisoned");
		let chain = guard.added.get(&genesis_hash)?;
		let chain_id = chain.implicit_id.or_else(|| chain.connection_ids.first().copied())?;
		Some(guard.client.lifecycle_state(chain_id))
	}

	/// Read the counters and gauges smoldot keeps for the running chain
	/// `source` describes. A parachain names its relay's genesis hash in
	/// `relay`.
	///
	/// The first read adds the chain once more, which smoldot serves from the
	/// services already running it, and later reads reuse that add until the
	/// chain stops. Concurrent reads of one chain take turns.
	///
	/// Fails with [`ProviderError::NotRunning`] when the client is not running
	/// the chain or, for a parachain, its relay, or stops running it before it
	/// answers.
	pub async fn read_metrics(
		&self,
		genesis_hash: [u8; 32],
		source: &ChainSource,
		relay: Option<[u8; 32]>,
	) -> Result<ChainMetrics, ProviderError> {
		let not_running = || ProviderError::NotRunning { genesis: genesis_hash };
		let inner = self.inner.get().ok_or_else(not_running)?;
		let reader = metrics_reader(
			&mut inner.lock().expect("light client mutex poisoned"),
			genesis_hash,
			source,
			relay,
		)?;

		let mut reads = reader.reads.lock().await;
		reads.last_request += 1;
		let request_id = reads.last_request;
		{
			let mut guard = inner.lock().expect("light client mutex poisoned");
			// A reader of a run that stopped names an add smoldot has removed, and
			// may since have given to another chain.
			let current =
				guard.added.get(&genesis_hash).and_then(|chain| chain.metrics_reader.as_ref());
			if !current.is_some_and(|current| Arc::ptr_eq(current, &reader)) {
				return Err(not_running());
			}
			guard
				.client
				.json_rpc_request(metrics::request(request_id), reader.chain_id)
				.map_err(|_| not_running())?;
		}
		// A read dropped while it waited leaves its answer queued, so answers
		// to earlier requests are skipped.
		loop {
			let frame = reads.responses.next().await.ok_or_else(not_running)?;
			if let Some(answer) = metrics::answer(&frame, request_id) {
				return answer;
			}
		}
	}

	/// Add `source` to the shared client as a [`JsonRpcConnection`]. For a
	/// parachain, `relay` carries its relay's genesis hash and resolved source.
	///
	/// Specs pass through [`dialable_spec`] first, so a `/wss`-only bootnode set
	/// is reachable on native targets.
	pub async fn connect(
		&self,
		genesis_hash: [u8; 32],
		source: &ChainSource,
		relay: Option<&([u8; 32], ChainSource)>,
		host_connection: bool,
	) -> Result<Box<dyn JsonRpcConnection>, ProviderError> {
		let (specification, database_content, statement_protocol) = match source {
			ChainSource::LightClient { specification, database_content, statement_protocol } => {
				(specification, database_content, statement_protocol)
			},
			#[cfg(feature = "ws")]
			ChainSource::RpcNode { .. } => {
				return Err(ProviderError::Transport {
					reason: "light backend invoked with a non-light chain source".to_owned(),
				});
			},
		};

		// Before the lock: this parses the whole spec and needs no shared state,
		// so holding the client mutex across it would stall every other connect.
		let specification = dialable_spec(specification);

		let inner = Arc::clone(self.inner());
		let mut guard = inner.lock().expect("light client mutex poisoned");

		// Ahead of the relay add below, so a refusal takes no chain reference
		// to unwind.
		if host_connection && guard.connections >= MAX_CONNECTIONS {
			return Err(ProviderError::TooManyConnections { limit: MAX_CONNECTIONS });
		}

		let relay_genesis = relay.map(|(genesis, _)| *genesis);
		let relay_id = relay
			.map(|(genesis, relay_source)| add_relay(&mut guard, *genesis, relay_source))
			.transpose()?;

		let held = if self.keep_running {
			keep_running(
				&mut guard,
				genesis_hash,
				&specification,
				database_content.as_deref(),
				*statement_protocol,
				relay,
			)
		} else {
			Ok(())
		};
		let added = held.and_then(|()| {
			add_chain(
				&mut guard.client,
				&specification,
				database_content.as_deref(),
				relay_id,
				AddChainConfigJsonRpc::Enabled {
					max_pending_requests: NonZero::new(MAX_PENDING_REQUESTS)
						.expect("budget is non-zero"),
					max_subscriptions: MAX_SUBSCRIPTIONS,
				},
				statement_protocol.then(statement_protocol_config),
			)
		});

		// No connection is constructed on the error path, so nothing would ever
		// release the reference taken on the relay above (smoldot rejects the
		// add when the spec's relay does not match the one supplied).
		let success = match added {
			Ok(success) => success,
			Err(error) => {
				if let Some(genesis) = relay_genesis {
					release_chain(&mut guard, genesis);
				}
				return Err(error);
			},
		};

		// Counted only once the add succeeded, so a failed connect leaves no
		// chain behind that `is_added` would report as running.
		let entry = guard.added.entry(genesis_hash).or_default();
		entry.connection_ids.push(success.chain_id);
		entry.refcount += 1;
		guard.connections += usize::from(host_connection);

		let responses = success.json_rpc_responses.expect("JSON-RPC was enabled for this chain");
		let lifecycle = guard.client.lifecycle_state(success.chain_id);
		drop(guard);

		// `send` synthesizes an error onto this channel when a request is refused,
		// so a full queue fails the caller fast instead of hanging. Bounded by the
		// same budget as the responses it stands in for: an unbounded one would
		// just move the growth it exists to prevent into the refusal path.
		let (errors_tx, errors_rx) = mpsc::channel(MAX_UNDELIVERED_FRAMES);
		let (closing_tx, closing_rx) = oneshot::channel();
		let (deadlines_tx, deadlines_rx) = mpsc::unbounded();

		Ok(Box::new(LightConnection {
			pipe: Arc::new(Pipe {
				inner,
				chain_id: success.chain_id,
				errors_tx: Mutex::new(errors_tx),
				undelivered: AtomicUsize::new(0),
				held: Mutex::new(Some(Vec::new())),
				closing: Mutex::new(Some(closing_tx)),
				admission: Mutex::new(Admission::default()),
				deadlines_tx,
			}),
			genesis_hash,
			host_connection,
			relay: relay_genesis,
			responses: Mutex::new(Some(ResponseSources {
				responses,
				errors: errors_rx,
				lifecycle,
				closing: closing_rx,
				deadlines: deadlines_rx,
			})),
		}))
	}
}

/// Add the relay chain for a parachain entry, reusing an already-added one and
/// taking a reference on it for the calling connection.
///
/// The relay is added with JSON-RPC disabled: it exists only so the parachain
/// can sync, and a direct connection to the relay genesis goes through its own
/// registry entry.
fn add_relay(
	guard: &mut LightInner,
	relay_genesis: [u8; 32],
	relay_source: &ChainSource,
) -> Result<ChainId, ProviderError> {
	// Only an implicit add can be handed to a parachain: a direct connection to
	// the same genesis is its own chain, and removing it would strand the
	// parachain that borrowed its id.
	if let Some(existing) = guard.added.get_mut(&relay_genesis) &&
		let Some(chain_id) = existing.implicit_id
	{
		existing.refcount += 1;
		return Ok(chain_id);
	}

	let (specification, database_content, statement_protocol) = match relay_source {
		ChainSource::LightClient { specification, database_content, statement_protocol } => {
			(specification, database_content, statement_protocol)
		},
		#[cfg(feature = "ws")]
		ChainSource::RpcNode { .. } => {
			return Err(ProviderError::UnknownRelay { relay: relay_genesis });
		},
	};

	add_implicit(
		guard,
		relay_genesis,
		&dialable_spec(specification),
		database_content.as_deref(),
		*statement_protocol,
		None,
	)
}

/// Keep `genesis_hash` running for the life of the client through an add of its
/// own that is never released. A parachain's hold also holds its relay.
/// `specification` is already [`dialable_spec`].
fn keep_running(
	guard: &mut LightInner,
	genesis_hash: [u8; 32],
	specification: &str,
	database_content: Option<&str>,
	statement_protocol: bool,
	relay: Option<&([u8; 32], ChainSource)>,
) -> Result<(), ProviderError> {
	if guard.added.get(&genesis_hash).is_some_and(|chain| chain.implicit_id.is_some()) {
		return Ok(());
	}
	let relay_id = relay
		.map(|(genesis, relay_source)| add_relay(guard, *genesis, relay_source))
		.transpose()?;
	let held = add_implicit(
		guard,
		genesis_hash,
		specification,
		database_content,
		statement_protocol,
		relay_id,
	);
	if held.is_err() &&
		let Some((genesis, _)) = relay
	{
		release_chain(guard, *genesis);
	}
	held.map(drop)
}

/// Add `genesis_hash` on the client's own account, with JSON-RPC disabled, and
/// take one reference on it for the caller.
fn add_implicit(
	guard: &mut LightInner,
	genesis_hash: [u8; 32],
	specification: &str,
	database_content: Option<&str>,
	statement_protocol: bool,
	relay: Option<ChainId>,
) -> Result<ChainId, ProviderError> {
	let success = add_chain(
		&mut guard.client,
		specification,
		database_content,
		relay,
		AddChainConfigJsonRpc::Disabled,
		statement_protocol.then(statement_protocol_config),
	)?;

	let entry = guard.added.entry(genesis_hash).or_default();
	entry.implicit_id = Some(success.chain_id);
	entry.refcount += 1;
	Ok(success.chain_id)
}

/// Drop one reference on `genesis_hash`. Once the last holder is gone, remove
/// the chain's metrics reader and its implicit add.
///
/// Callers must have already removed (or never added) what held the reference.
/// For a relay that is the parachain's own add, so no live chain still depends
/// on the relay once it goes.
fn release_chain(guard: &mut LightInner, genesis_hash: [u8; 32]) {
	let Entry::Occupied(mut entry) = guard.added.entry(genesis_hash) else {
		return;
	};
	entry.get_mut().refcount -= 1;
	if entry.get().refcount > 0 {
		return;
	}
	let chain = entry.remove();
	if let Some(reader) = chain.metrics_reader {
		let _: () = guard.client.remove_chain(reader.chain_id);
	}
	// A connection removes the chain it added itself. Only an implicit relay
	// has no owner to do that for it.
	if let Some(relay_id) = chain.implicit_id {
		let _: () = guard.client.remove_chain(relay_id);
	}
}

/// A JSON-RPC add of a running chain that does not hold the chain, which
/// [`LightState::read_metrics`] sends its requests through.
///
/// It ends with the chain: when the chain's last holder goes, the add is
/// removed and its responses end.
struct MetricsReader {
	chain_id: ChainId,
	/// Held for the whole of a read, so reads of one chain take turns.
	reads: futures::lock::Mutex<MetricsReads>,
}

/// What one read of a [`MetricsReader`] needs to itself.
struct MetricsReads {
	responses: JsonRpcResponses<Platform>,
	/// Id of the latest request sent, so a read finds its own answer.
	last_request: u64,
}

/// The metrics reader of the running chain `source` describes, added on the
/// first read. A parachain names its relay's genesis hash in `relay`.
fn metrics_reader(
	guard: &mut LightInner,
	genesis_hash: [u8; 32],
	source: &ChainSource,
	relay: Option<[u8; 32]>,
) -> Result<Arc<MetricsReader>, ProviderError> {
	let not_running = || ProviderError::NotRunning { genesis: genesis_hash };
	let chain = guard.added.get(&genesis_hash).ok_or_else(not_running)?;
	if let Some(reader) = &chain.metrics_reader {
		return Ok(Arc::clone(reader));
	}
	let specification = match source {
		ChainSource::LightClient { specification, .. } => dialable_spec(specification),
		#[cfg(feature = "ws")]
		ChainSource::RpcNode { .. } => return Err(not_running()),
	};
	// The relay a parachain syncs through is always an implicit add; see
	// `add_relay`. A running parachain holds it, so a relay that is not
	// running means the parachain is not either.
	let relay_id = relay
		.map(|relay| {
			guard
				.added
				.get(&relay)
				.and_then(|chain| chain.implicit_id)
				.ok_or_else(not_running)
		})
		.transpose()?;

	// The same spec and relay as the running chain, so smoldot serves it from
	// the same services rather than syncing it again.
	let success = add_chain(
		&mut guard.client,
		&specification,
		None,
		relay_id,
		AddChainConfigJsonRpc::Enabled {
			max_pending_requests: READER_MAX_PENDING_REQUESTS,
			max_subscriptions: READER_MAX_SUBSCRIPTIONS,
		},
		None,
	)?;
	let reader = Arc::new(MetricsReader {
		chain_id: success.chain_id,
		reads: futures::lock::Mutex::new(MetricsReads {
			responses: success.json_rpc_responses.expect("JSON-RPC was enabled for this chain"),
			last_request: 0,
		}),
	});
	let chain = guard
		.added
		.get_mut(&genesis_hash)
		.expect("looked up above, under the same lock");
	chain.metrics_reader = Some(Arc::clone(&reader));
	Ok(reader)
}

/// Add a chain to `client` with the transaction budget every add declares.
/// `specification` is already [`dialable_spec`].
fn add_chain(
	client: &mut Client<Platform, ()>,
	specification: &str,
	database_content: Option<&str>,
	relay: Option<ChainId>,
	json_rpc: AddChainConfigJsonRpc,
	statement_protocol_config: Option<StatementProtocolConfig>,
) -> Result<AddChainSuccess<Platform>, ProviderError> {
	client
		.add_chain(AddChainConfig {
			user_data: (),
			specification,
			database_content: database_content.unwrap_or(""),
			potential_relay_chains: relay.into_iter(),
			json_rpc,
			statement_protocol_config,
			max_pending_transactions: NonZero::new(MAX_PENDING_TRANSACTIONS)
				.expect("budget is non-zero"),
		})
		.map_err(|err| ProviderError::AddChain { reason: err.to_string() })
}

fn statement_protocol_config() -> StatementProtocolConfig {
	StatementProtocolConfig::new(
		const { NonZeroUsize::new(STATEMENT_MAX_SEEN).expect("budget is non-zero") },
		STATEMENT_FALSE_POSITIVE_RATE,
		statement_seed(),
		STATEMENT_AFFINITY_UPDATE_INTERVAL,
	)
}

/// Random bloom-filter seed from the target's entropy source.
fn statement_seed() -> u128 {
	#[cfg(not(target_arch = "wasm32"))]
	{
		rand::random()
	}
	#[cfg(target_arch = "wasm32")]
	{
		let mut bytes = [0u8; 16];
		getrandom::getrandom(&mut bytes).expect("the browser provides entropy");
		u128::from_le_bytes(bytes)
	}
}

/// One added smoldot chain exposed as a raw JSON-RPC pipe.
struct LightConnection {
	pipe: Arc<Pipe>,
	host_connection: bool,
	/// Genesis of the chain this connection is for. Its reference is released
	/// on close, which is what stops reporting the chain as running.
	genesis_hash: [u8; 32],
	/// Genesis of the implicit relay this connection holds a reference on, if
	/// it is a parachain; released on close.
	relay: Option<[u8; 32]>,
	/// Taken once by `responses()`.
	responses: Mutex<Option<ResponseSources>>,
}

/// What `responses()` merges into the stream it hands out.
struct ResponseSources {
	responses: JsonRpcResponses<Platform>,
	/// Receiver for [`Pipe::errors_tx`].
	errors: mpsc::Receiver<String>,
	/// Watched until the chain first syncs, which releases the held requests.
	lifecycle: Subscription,
	/// Resolves when the connection closes.
	closing: oneshot::Receiver<()>,
	deadlines: mpsc::UnboundedReceiver<(u64, oneshot::Receiver<()>)>,
}

/// The request side of a connection, shared with the stream that releases
/// held requests once the chain syncs.
struct Pipe {
	inner: Arc<Mutex<LightInner>>,
	chain_id: ChainId,
	/// Synthetic JSON-RPC error frames for requests smoldot rejected, merged
	/// into the response stream so the caller fails fast.
	errors_tx: Mutex<mpsc::Sender<String>>,
	/// Frames owed to the consumer, bounded by [`MAX_UNDELIVERED_FRAMES`].
	undelivered: AtomicUsize,
	/// Requests sent before the chain first synced, in send order. `None`
	/// once they are released, after which requests go straight to smoldot.
	held: Mutex<Option<Vec<String>>>,
	/// Taken by `close`, which ends the wait for the chain to sync. `None`
	/// means the connection is closed.
	closing: Mutex<Option<oneshot::Sender<()>>>,
	admission: Mutex<Admission>,
	deadlines_tx: mpsc::UnboundedSender<(u64, oneshot::Receiver<()>)>,
}

/// Decrement `counter` unless it is already zero.
///
/// Subscription notifications arrive without a matching request, so a plain
/// `fetch_sub` would wrap past zero and, being a `usize`, land on a value that
/// refuses every later request. Written as a compare-exchange loop because the
/// saturating helper on atomics is nightly-only.
fn decrement_saturating(counter: &AtomicUsize) {
	let mut current = counter.load(Ordering::Acquire);
	while current > 0 {
		match counter.compare_exchange_weak(
			current,
			current - 1,
			Ordering::AcqRel,
			Ordering::Acquire,
		) {
			Ok(_) => return,
			Err(actual) => current = actual,
		}
	}
}

/// Whether smoldot can only answer `request` once the chain has synced.
///
/// A request without a readable method is forwarded, since smoldot rejects it
/// without consulting the chain.
fn waits_for_sync(request: &str) -> bool {
	let Ok(value) = serde_json::from_str::<serde_json::Value>(request) else {
		return false;
	};
	value.get("method").and_then(serde_json::Value::as_str).is_some_and(|method| {
		method == HELD_UNTIL_SYNC ||
			!ANSWERED_BEFORE_SYNC.iter().any(|prefix| method.starts_with(prefix))
	})
}

/// Resolve once the chain first reports [`Phase::Ready`], or once it is
/// removed, which only follows this connection closing.
async fn first_ready(mut lifecycle: Subscription) {
	while let Some(state) = lifecycle.next().await {
		if state.phase == Phase::Ready {
			return;
		}
	}
}

impl Pipe {
	fn is_closed(&self) -> bool {
		self.closing.lock().expect("closing mutex poisoned").is_none()
	}

	fn send(&self, request: String) {
		// Parsed before taking the client lock, which every connection shares.
		let holding = self.held.lock().expect("held requests mutex poisoned").is_some();
		let needs_sync = holding && waits_for_sync(&request);

		// The chain-removal check and the request must happen under the same
		// lock: json_rpc_request panics on a removed ChainId.
		let mut guard = self.inner.lock().expect("light client mutex poisoned");
		if self.is_closed() {
			return;
		}

		// smoldot would queue this without limit, so the backpressure is ours to
		// apply: a consumer that stops reading stops being sent work.
		if self.undelivered.load(Ordering::Acquire) >= MAX_UNDELIVERED_FRAMES {
			drop(guard);
			self.refuse(&request, "light client response queue full");
			return;
		}

		self.undelivered.fetch_add(1, Ordering::AcqRel);
		if needs_sync &&
			let Some(held) = self.held.lock().expect("held requests mutex poisoned").as_mut()
		{
			held.push(request);
			return;
		}
		if let Err(rejected) = self.forward(&mut guard, request) {
			drop(guard);
			self.reject(&rejected);
		}
	}

	/// Hand `request`, already counted in `undelivered`, to smoldot, returning
	/// it if smoldot refuses it.
	fn forward(&self, guard: &mut LightInner, request: String) -> Result<(), String> {
		let (action, deadline) =
			self.admission.lock().expect("admission mutex poisoned").request(request);
		if let Some(deadline) = deadline {
			let _ = self.deadlines_tx.unbounded_send(deadline);
		}
		self.apply(guard, action)
	}

	fn apply(&self, guard: &mut LightInner, action: Action) -> Result<(), String> {
		match action {
			Action::Forward(request) => {
				guard.client.json_rpc_request(request, self.chain_id).map_err(
					|HandleRpcError::TooManyPendingRequests { json_rpc_request }| json_rpc_request,
				)
			},
			Action::Reply(frame) => {
				let _ = self.errors_tx.lock().expect("error frames mutex poisoned").try_send(frame);
				Ok(())
			},
			Action::Ignore => Ok(()),
		}
	}

	fn response(&self, frame: String) -> Option<String> {
		if !Admission::needs_inspection(&frame) {
			return Some(frame);
		}
		let action = self.admission.lock().expect("admission mutex poisoned").response(frame);
		match action {
			Action::Reply(frame) => Some(frame),
			other @ Action::Forward(_) => {
				let mut guard = self.inner.lock().expect("light client mutex poisoned");
				if self.is_closed() {
					return None;
				}
				if let Err(rejected) = self.apply(&mut guard, other) {
					self.reject(&rejected);
				}
				None
			},
			Action::Ignore => None,
		}
	}

	fn expire(&self, id: u64) -> Option<String> {
		match self.admission.lock().expect("admission mutex poisoned").expire(id) {
			Action::Reply(frame) => Some(frame),
			_ => None,
		}
	}

	/// Forward the requests held while the chain was syncing, in send order.
	fn release_held(&self) {
		let mut guard = self.inner.lock().expect("light client mutex poisoned");
		if self.is_closed() {
			return;
		}
		let Some(held) = self.held.lock().expect("held requests mutex poisoned").take() else {
			return;
		};
		for request in held {
			if let Err(rejected) = self.forward(&mut guard, request) {
				self.reject(&rejected);
			}
		}
	}

	/// Answer a request smoldot refused. Not reachable while the chain is live
	/// (smoldot's queue is unbounded), but it owes the caller a frame either way.
	///
	/// `request` is what smoldot was handed, which for a statement submission
	/// may be a private allowance request: the frame goes out under the id the
	/// consumer sent.
	fn reject(&self, request: &str) {
		let refused = self.admission.lock().expect("admission mutex poisoned").refused(request);
		let Some(request) = refused else {
			return;
		};
		self.undelivered.fetch_sub(1, Ordering::AcqRel);
		self.refuse(&request, "light client request queue full");
	}

	/// Refuse `request` with a synthetic error frame, keeping the connection
	/// alive. The consumer correlates by id, so a dropped request without a
	/// frame for its id would leave it waiting forever.
	fn refuse(&self, request: &str, reason: &str) {
		tracing::warn!(reason, "refusing a light-client request");
		let Some(frame) = synthetic_error_frame(request, reason) else {
			return;
		};
		// A full error channel means the consumer is not draining even the
		// refusals, so the frame is dropped rather than queued behind them.
		if self
			.errors_tx
			.lock()
			.expect("error frames mutex poisoned")
			.try_send(frame)
			.is_ok()
		{
			self.undelivered.fetch_add(1, Ordering::AcqRel);
		}
	}
}

impl JsonRpcConnection for LightConnection {
	fn send(&self, request: String) {
		self.pipe.send(request);
	}

	fn responses(&self) -> BoxStream<'static, String> {
		let Some(sources) = self.responses.lock().expect("responses mutex poisoned").take() else {
			return stream::empty().boxed();
		};
		let pipe = Arc::clone(&self.pipe);
		let responses = stream::unfold(sources.responses, |mut responses| async move {
			responses.next().await.map(|item| (item, responses))
		})
		.filter_map(move |frame| future::ready(pipe.response(frame)));
		let pipe = Arc::clone(&self.pipe);
		let deadlines = sources
			.deadlines
			.map(|(id, cancelled)| async move {
				let delay = core::pin::pin!(futures_timer::Delay::new(ALLOWANCE_READ_TIMEOUT));
				match future::select(delay, cancelled).await {
					future::Either::Left(_) => Some(id),
					future::Either::Right(_) => None,
				}
			})
			.buffer_unordered(MAX_UNDELIVERED_FRAMES)
			.filter_map(move |id| future::ready(id.and_then(|id| pipe.expire(id))));
		let pipe = Arc::clone(&self.pipe);
		// Yields nothing: it ends once the chain syncs, releasing what was
		// held, or once the connection closes.
		let release = stream::once(async move {
			let ready = core::pin::pin!(first_ready(sources.lifecycle));
			future::select(ready, sources.closing).await;
			pipe.release_held();
		})
		.filter_map(|()| core::future::ready(None));
		let pipe = Arc::clone(&self.pipe);
		stream::select(
			stream::select(stream::select(responses, sources.errors), deadlines),
			release,
		)
		.inspect(move |_| decrement_saturating(&pipe.undelivered))
		.boxed()
	}

	// Skips what a poisoned lock guards instead of panicking: `Drop` runs this, and a
	// panic there while another panic unwinds aborts the process.
	fn close(&self) {
		let Ok(mut guard) = self.pipe.inner.lock() else {
			return;
		};
		if self.pipe.closing.lock().ok().and_then(|mut closing| closing.take()).is_none() {
			return;
		}
		guard.connections -= usize::from(self.host_connection);
		// Removal makes JsonRpcResponses::next() return None; dropping `closing`
		// above and closing the error channel end the other two parts of the
		// merged stream, so `responses()` terminates cleanly.
		let _: () = guard.client.remove_chain(self.pipe.chain_id);
		if let Some(chain) = guard.added.get_mut(&self.genesis_hash) {
			chain.connection_ids.retain(|id| *id != self.pipe.chain_id);
		}
		release_chain(&mut guard, self.genesis_hash);

		// This connection's own chain is already removed above, so no live chain
		// still depends on the relay it held a reference on.
		if let Some(relay_genesis) = self.relay {
			release_chain(&mut guard, relay_genesis);
		}

		if let Ok(mut errors_tx) = self.pipe.errors_tx.lock() {
			errors_tx.close_channel();
		}
		self.pipe.deadlines_tx.close_channel();
		if let Ok(mut admission) = self.pipe.admission.lock() {
			*admission = Admission::default();
		}
		// An untaken response stream keeps smoldot's JSON-RPC service for the
		// chain alive, and with it the chain's lifecycle.
		if let Ok(mut responses) = self.responses.lock() {
			responses.take();
		}
	}
}

impl Drop for LightConnection {
	fn drop(&mut self) {
		self.close();
	}
}

#[cfg(test)]
mod tests;
