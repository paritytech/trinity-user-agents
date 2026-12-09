//! Swift/UniFFI bindings (the `uniffi` feature, native targets).
//!
//! Exposes the embedded smoldot [`ChainProvider`](crate::platform::ChainProvider)
//! to Swift (and other UniFFI targets): build a provider, connect to a chain by
//! genesis hash, and drive the raw JSON-RPC string pipe. Relay topology and
//! statement-store placement come from a stack's descriptor, with the chain
//! specs the host fetched, or from the bundled network catalog, where the
//! only argument a host supplies is the genesis hash.
//!
//! [`ChainProvider::with_rpc_nodes`] builds a provider that serves the chains
//! it is given from remote nodes instead, bypassing the light client. Either
//! way the host connects by genesis hash alone, and the provider picks the
//! route.
//!
//! Inbound responses are delivered to a foreign [`ChainMessageListener`]; a
//! background thread pumps the response stream and invokes it until the
//! connection closes.
//!
//! The `tracing` calls in this module are not observable here. `tracing-subscriber`
//! is pulled in by the `js` feature alone and `mod logging` is `wasm32`-only, so a
//! build with `--features uniffi` has no way to install a subscriber and every
//! `warn!` field goes unformatted. The provider also ships as its own staticlib, so
//! a subscriber installed by another crate in the same app reaches a different
//! `tracing-core`. Treat the returned errors as the whole contract: a native host
//! learns nothing from the logs.

use core::{future::Future, time::Duration};
use std::{
	fmt,
	sync::{Arc, OnceLock, Weak},
};

use crate::platform::{ChainProvider as _, JsonRpcConnection};
use futures::{
	executor::block_on,
	stream::{BoxStream, StreamExt},
};

use crate::{
	ChainLifecycle, ChainMetrics, EmbeddedChainProvider, LightSpecSource, LightStack,
	storage::{StorageClient, StorageClientError},
};

// uniffi has no fixed-size array type, so a genesis hash crosses as bytes and
// converts back here. `custom_type!` only accepts a single identifier, which is
// all this private name is for.
type GenesisHash = [u8; 32];

uniffi::custom_type!(GenesisHash, Vec<u8>, {
	remote,
	lower: |hash| hash.to_vec(),
	try_lift: |bytes| Ok(bytes.as_slice().try_into()?),
});

/// Errors surfaced to the foreign caller.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ChainProviderError {
	/// The chain could not be connected (unknown genesis, transport failure).
	#[error("{reason}")]
	Connect {
		/// Human-readable failure reason.
		reason: String,
	},
	/// The genesis hash was not exactly 32 bytes.
	#[error("genesis hash must be 32 bytes")]
	BadGenesis,
	/// The host's listener failed in a way it did not declare.
	#[error("{reason}")]
	Listener {
		/// Human-readable failure reason.
		reason: String,
	},
	/// The light client is not running the chain to watch, so connect to it
	/// first.
	#[error(
		"the light client is not running chain 0x{}; connect to it first",
		hex::encode(genesis_hash)
	)]
	NotRunning {
		/// Genesis hash of the chain asked for.
		genesis_hash: Vec<u8>,
	},
	/// Every connection slot of the light client is taken. Connections and
	/// metrics watches share them. A connection hands its slot back when it is
	/// disconnected, and a metrics watch once its listener's `on_ended` fires.
	#[error("the light client already holds {limit} connections and metrics watches")]
	TooManyConnections {
		/// How many slots there are.
		limit: u32,
	},
	/// A metrics watch was asked for with an interval under 1 ms or over
	/// `i32::MAX` ms (about 24.8 days).
	#[error("a metrics watch interval must be from 1 ms to {} ms", i32::MAX)]
	IntervalOutOfRange,
	/// A watch could not start for a reason the variants above do not name,
	/// such as no thread being available to deliver it.
	#[error("{reason}")]
	Watch {
		/// Human-readable failure reason.
		reason: String,
	},
	/// Storage the host owns, or the snapshot taken to feed it, failed.
	#[error("{reason}")]
	Storage {
		/// Human-readable failure reason.
		reason: String,
	},
	/// A stack's link or descriptor was refused, or the provider has no stack.
	#[error("{reason}")]
	Stack {
		/// Human-readable failure reason.
		reason: String,
	},
	/// A light spec is not the one the stack's descriptor names for the chain.
	/// Fetch the descriptor again before refusing the stack.
	#[error("{reason}")]
	LightSpec {
		/// Genesis hash of the chain the spec was handed over for.
		genesis_hash: Vec<u8>,
		/// Human-readable failure reason.
		reason: String,
	},
}

impl From<uniffi::UnexpectedUniFFICallbackError> for ChainProviderError {
	fn from(err: uniffi::UnexpectedUniFFICallbackError) -> Self {
		// Without this the generic converter panics, and `panic = "abort"` on
		// the shipping profile turns a listener's exception into a process
		// abort rather than an ended stream.
		tracing::warn!(
			reason = %err.reason,
			"chain listener threw an undeclared error; reporting it as a rejection"
		);
		ChainProviderError::Listener { reason: bounded_reason(err.reason) }
	}
}

/// Why the pump stopped delivering a connection's responses.
///
/// This says what the core observed, not whether a reconnect is wanted. On the
/// light-client path a response stream ends only when the connection is closed,
/// including by this host's own `disconnect()` or by dropping the handle, so
/// `StreamEnded` is usually the host's own teardown coming back to it. A host
/// that reconnects on it without checking its own intent will reconnect to a
/// connection it deliberately closed.
///
/// New variants may be added, so a Swift host should carry an `@unknown
/// default` and a Kotlin host an `else` branch.
///
/// Reconnecting is done from another thread, and a serial one: a listener
/// callback runs on the pump thread, and `ChainProvider::connect` refuses to
/// run there. Hopping to a concurrent queue lets reconnects run in parallel,
/// and each one costs a thread plus a chain-spec parse.
///
/// Do not re-queue work with `send` from `on_closed`. By then the connection
/// is closed either way: `close()` is what ended the stream on `StreamEnded`,
/// and the pump closes it before reporting `ListenerFailed`. `send` on a
/// closed connection is dropped silently, with no error and no frame for the
/// request's id, so a consumer correlating by id would wait forever. From `on_message`, where the
/// connection is still open, `send` behaves normally. `disconnect` is
/// idempotent and safe to call from either callback.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ChainCloseReason {
	/// The response stream ended.
	///
	/// On the light client that stream ends only when the connection is
	/// closed, so there it is your own teardown arriving back: `disconnect()`,
	/// or dropping the handle. On a remote node it also ends when the node
	/// drops the socket or goes silent, and the provider does not reconnect.
	StreamEnded,
	/// This listener returned an error from `on_message`, so the connection was
	/// closed under it.
	///
	/// A listener that rejects frames while it is shutting down reports this
	/// even when the host asked for the teardown: `on_message` blocks in
	/// foreign code, so a `disconnect()` can land while a frame is already in
	/// flight, and rejecting that frame is a listener failure like any other.
	ListenerFailed {
		/// What the listener reported, bounded to 256 characters. For logs
		/// and diagnostics: a
		/// host that needs to branch on its own failure modes should track them
		/// where it raised them.
		reason: String,
	},
}

thread_local! {
	/// Set while this thread is pumping a connection's responses, so every
	/// foreign listener callback runs with it true.
	static PUMPING: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// Marks the pump thread for the length of one connection's pumping.
struct PumpGuard(bool);

impl PumpGuard {
	fn enter() -> Self {
		Self(PUMPING.replace(true))
	}
}

impl Drop for PumpGuard {
	fn drop(&mut self) {
		// Restore rather than clear: the spawn site and `pump_responses` both
		// hold one, and an inner drop must not clear the outer's flag.
		PUMPING.set(self.0);
	}
}

/// Longest listener-authored reason carried back to a host.
///
/// The string is whatever the foreign listener threw, so it is unbounded at the
/// source and crosses the boundary twice. 256 is the same order the host
/// callback adapters bound their own reasons to, though each counts in its
/// platform's unit: this one counts Unicode scalar values, so it never splits a
/// character.
pub const CLOSE_REASON_MAX_CHARS: usize = 256;

/// Bound a listener-authored reason to [`CLOSE_REASON_MAX_CHARS`] characters.
/// Render `value` into at most [`CLOSE_REASON_MAX_CHARS`] characters without
/// materializing the whole rendering first. A listener's reason is unbounded at
/// the source, so `to_string()` on it peaks far above what we keep.
fn bounded_display(value: &dyn fmt::Display) -> String {
	use fmt::Write as _;

	struct Capped {
		out: String,
		remaining: usize,
	}

	impl fmt::Write for Capped {
		fn write_str(&mut self, text: &str) -> fmt::Result {
			for character in text.chars() {
				if self.remaining == 0 {
					return Ok(());
				}
				self.out.push(character);
				self.remaining -= 1;
			}
			Ok(())
		}
	}

	let mut capped = Capped { out: String::new(), remaining: CLOSE_REASON_MAX_CHARS };
	// Writing into a String cannot fail.
	let _ = write!(capped, "{value}");
	capped.out
}

fn bounded_reason(reason: String) -> String {
	match reason.char_indices().nth(CLOSE_REASON_MAX_CHARS) {
		Some((end, _)) => reason[..end].to_string(),
		None => reason,
	}
}

/// Read a foreign-supplied genesis hash. UniFFI has no fixed-size array type,
/// so every method taking one takes a `Vec<u8>` and checks its length here.
fn genesis_from(genesis_hash: Vec<u8>) -> Result<[u8; 32], ChainProviderError> {
	genesis_hash.try_into().map_err(|_| ChainProviderError::BadGenesis)
}

/// A builder for the stack `link` points to, with `light_specs` checked.
fn stack_builder(
	link: &str,
	descriptor: &[u8],
	light_specs: Vec<LightSpec>,
) -> Result<crate::EmbeddedChainProviderBuilder, ChainProviderError> {
	let stack = LightStack::open(link, descriptor).map_err(stack_error)?;
	for LightSpec { genesis_hash, spec } in light_specs {
		stack.add_light_spec(genesis_from(genesis_hash)?, &spec).map_err(stack_error)?;
	}
	Ok(EmbeddedChainProvider::builder().stack(stack))
}

/// A refused stack or light spec, as the foreign caller sees it.
fn stack_error(error: crate::ProviderError) -> ChainProviderError {
	let reason = error.to_string();
	match error {
		crate::ProviderError::LightSpec { genesis, .. } |
		crate::ProviderError::UnknownGenesis { genesis } => {
			ChainProviderError::LightSpec { genesis_hash: genesis.to_vec(), reason }
		},
		_ => ChainProviderError::Stack { reason },
	}
}

/// Where the host fetches each light spec of the stack `link` points to, from
/// its `descriptor` as served, in the descriptor's order. A chain the
/// descriptor names no light spec for is left out. Fails with `Stack` when the
/// link or the descriptor is refused.
#[uniffi::export]
pub fn stack_light_specs(
	link: String,
	descriptor: Vec<u8>,
) -> Result<Vec<LightSpecSource>, ChainProviderError> {
	Ok(LightStack::open(&link, &descriptor).map_err(stack_error)?.light_specs())
}

/// Sink for a connection's inbound JSON-RPC responses and notifications,
/// implemented on the foreign (Swift) side.
#[uniffi::export(foreign)]
pub trait ChainMessageListener: Send + Sync {
	/// Called for each JSON-RPC response or notification string.
	fn on_message(&self, message: String) -> Result<(), ChainProviderError>;
	/// Called once the connection has closed, whichever way it ended.
	fn on_closed(&self, reason: ChainCloseReason) -> Result<(), ChainProviderError>;
}

/// Sink for a chain's lifecycle, implemented on the foreign side.
#[uniffi::export(foreign)]
pub trait ChainLifecycleListener: Send + Sync {
	/// Called with the current state, then once per change.
	fn on_lifecycle(&self, state: ChainLifecycle) -> Result<(), ChainProviderError>;
	/// Called once the watch has ended, for any reason. A watch ends when it is
	/// stopped or the chain stops running, and when `on_lifecycle` fails.
	fn on_ended(&self) -> Result<(), ChainProviderError>;
}

/// Sink for a chain's metrics, implemented on the foreign side.
#[uniffi::export(foreign)]
pub trait ChainMetricsListener: Send + Sync {
	/// Called with a reading at once, then with each next one at least the
	/// watch's interval after the call before returned.
	fn on_metrics(&self, metrics: ChainMetrics) -> Result<(), ChainProviderError>;
	/// Called once the watch has ended, for any reason. A watch ends when it is
	/// stopped or the chain stops running, and when `on_metrics` fails.
	fn on_ended(&self) -> Result<(), ChainProviderError>;
}

/// Without this the generic converter panics, so a store that throws anything
/// it did not declare would kill the process rather than fail the one call.
///
/// It lives here rather than beside the type because the reason is
/// foreign-authored, and this is where the crate bounds foreign text.
impl From<uniffi::UnexpectedUniFFICallbackError> for StorageClientError {
	fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
		tracing::warn!(
			reason = %error.reason,
			"storage threw an undeclared error, reported as a storage failure"
		);
		StorageClientError::new(bounded_reason(error.reason))
	}
}

/// A chain served by a remote JSON-RPC node.
#[derive(uniffi::Record)]
pub struct RpcNode {
	/// The chain's 32-byte genesis hash.
	pub genesis_hash: Vec<u8>,
	/// The node's `ws://` or `wss://` endpoint.
	pub url: String,
}

/// The light spec of one chain of a stack, as the host fetched it.
#[derive(uniffi::Record)]
pub struct LightSpec {
	/// Genesis hash of the chain (32 bytes).
	pub genesis_hash: Vec<u8>,
	/// The bytes served at the `lightSpec.url` the descriptor names.
	pub spec: Vec<u8>,
}

/// Chain provider. One built with [`new`](ChainProvider::new),
/// [`with_storage`](ChainProvider::with_storage) or a stack constructor runs
/// every connection on its single embedded light client, so construct one per
/// process, or one per stack on a host that runs several, and share it. One
/// built with [`with_rpc_nodes`](ChainProvider::with_rpc_nodes) serves only the
/// chains it was given, each from its node.
#[derive(uniffi::Object)]
pub struct ChainProvider {
	inner: EmbeddedChainProvider,
	routes: Routes,
}

/// Where a provider sends a connection for a genesis hash.
enum Routes {
	/// The bundled catalog or the provider's stack, on the embedded light client.
	LightClient,
	/// The registered remote nodes, and nothing else.
	RpcNodes,
}

#[uniffi::export]
impl ChainProvider {
	/// Create a provider backed by the bundled network catalog, with nowhere
	/// to keep finalized state: every chain syncs from the chain-spec
	/// checkpoint on every run, and [`load_database`](Self::load_database) and
	/// [`save_database`](Self::save_database) fail rather than quietly doing nothing.
	///
	/// Use [`with_storage`](Self::with_storage) to resume from state the host
	/// keeps for it, or [`for_stack_with_storage`](Self::for_stack_with_storage)
	/// for a stack.
	#[uniffi::constructor]
	pub fn new() -> Arc<Self> {
		Arc::new(Self {
			inner: EmbeddedChainProvider::builder().catalog().build(),
			routes: Routes::LightClient,
		})
	}

	/// Create a provider that reads and writes database blobs through `client`.
	///
	/// The crate stores nothing itself, so a provider built with
	/// [`new`](Self::new) syncs every chain from the chain-spec checkpoint on
	/// every run. The host owns where the bytes live and therefore whether they
	/// are backed up, encrypted, or excluded from cloud sync.
	#[uniffi::constructor(name = "with_storage")]
	pub fn with_storage(client: Arc<dyn StorageClient>) -> Arc<Self> {
		Arc::new(Self {
			inner: EmbeddedChainProvider::builder().catalog().storage(client).build(),
			routes: Routes::LightClient,
		})
	}

	/// Create a provider that serves each of `nodes`' chains from its node and
	/// refuses any other chain, rather than starting the light client for it. A
	/// later node for the same genesis hash replaces the earlier one.
	///
	/// The light client starts only on a light-client connect, so this provider
	/// never starts it and is cheap to build. A host that rotates between nodes
	/// builds one per node.
	#[uniffi::constructor(name = "with_rpc_nodes")]
	pub fn with_rpc_nodes(nodes: Vec<RpcNode>) -> Result<Arc<Self>, ChainProviderError> {
		let builder =
			nodes.into_iter().try_fold(EmbeddedChainProvider::builder(), |builder, node| {
				// The parse error is enough on its own: echoing the url could leak
				// a key embedded in it.
				let url = url::Url::parse(&node.url).map_err(|error| {
					ChainProviderError::Connect { reason: format!("invalid url: {error}") }
				})?;
				Ok::<_, ChainProviderError>(
					builder
						.chain(genesis_from(node.genesis_hash)?, crate::ChainSource::rpc_node(url)),
				)
			})?;
		Ok(Arc::new(Self { inner: builder.build(), routes: Routes::RpcNodes }))
	}

	/// Create a provider for a Trinity stack, with nowhere to keep finalized
	/// state, so [`load_database`](Self::load_database) and
	/// [`save_database`](Self::save_database) fail on it; use
	/// [`for_stack_with_storage`](Self::for_stack_with_storage) to keep it.
	///
	/// `link` and `descriptor` are the stack's link and its descriptor as
	/// served, opened as [`LightStack::open`] does. `light_specs` are the
	/// specs fetched from the URLs `stack_light_specs` lists. A chain left out
	/// is unknown until [`add_light_spec`](Self::add_light_spec) supplies it.
	///
	/// When the stack's `generation` changes, disconnect every connection of
	/// the previous provider, stop saving through it and drop it before
	/// creating the next one. Both store under the same stack and genesis
	/// hash, so a save from the previous one replaces the next one's state.
	///
	/// Fails with `Stack` when the link or the descriptor is refused, and with
	/// `LightSpec` when a spec is not the one the descriptor names.
	#[uniffi::constructor(name = "for_stack")]
	pub fn for_stack(
		link: String,
		descriptor: Vec<u8>,
		light_specs: Vec<LightSpec>,
	) -> Result<Arc<Self>, ChainProviderError> {
		let builder = stack_builder(&link, &descriptor, light_specs)?;
		Ok(Arc::new(Self { inner: builder.build(), routes: Routes::LightClient }))
	}

	/// [`for_stack`](Self::for_stack), keeping database blobs through `client`
	/// as [`with_storage`](Self::with_storage) does.
	#[uniffi::constructor(name = "for_stack_with_storage")]
	pub fn for_stack_with_storage(
		link: String,
		descriptor: Vec<u8>,
		light_specs: Vec<LightSpec>,
		client: Arc<dyn StorageClient>,
	) -> Result<Arc<Self>, ChainProviderError> {
		let builder = stack_builder(&link, &descriptor, light_specs)?;
		Ok(Arc::new(Self { inner: builder.storage(client).build(), routes: Routes::LightClient }))
	}

	/// Hand over the light spec of the stack's chain with `genesis_hash` after
	/// the provider was created. A chain that is already running keeps the
	/// spec it started with.
	///
	/// Fails with `LightSpec` when the spec is not the one the descriptor
	/// names or the chain is not in the stack, and with `Stack` on a provider
	/// created without one.
	pub fn add_light_spec(
		&self,
		genesis_hash: Vec<u8>,
		spec: Vec<u8>,
	) -> Result<(), ChainProviderError> {
		self.inner
			.add_light_spec(genesis_from(genesis_hash)?, &spec)
			.map_err(stack_error)
	}

	/// Read the stored blob for `genesis_hash` into this provider, so the next
	/// [`connect`](Self::connect) to that chain resumes from finalized state
	/// instead of syncing from the chain-spec checkpoint. Answers whether a
	/// blob is now in hand.
	///
	/// Fails when the provider was built through [`new`](Self::new) or
	/// [`for_stack`](Self::for_stack), which have nowhere to keep blobs. A
	/// chain that never warms up looks exactly like one with nothing stored
	/// yet, so the missing store is reported rather than swallowed: build with
	/// [`with_storage`](Self::with_storage) or
	/// [`for_stack_with_storage`](Self::for_stack_with_storage). It also
	/// fails for a genesis `connect` refuses too: one outside the bundled
	/// catalog, or a stack's chain with no light spec yet.
	///
	/// [`connect`](Self::connect) reads the store itself for a chain that is
	/// not running, so calling this first only moves the read earlier. Never
	/// call it from a listener callback.
	pub async fn load_database(&self, genesis_hash: Vec<u8>) -> Result<bool, ChainProviderError> {
		self.inner
			.load_database(genesis_from(genesis_hash)?)
			.await
			// Bounded here rather than in an adapter: a foreign store authors
			// this reason, so it is unbounded at the source and crosses the
			// boundary twice.
			.map_err(|error| ChainProviderError::Storage {
				reason: bounded_reason(error.to_string()),
			})
	}

	/// Snapshot the finalized state for `genesis_hash` and hand it to storage.
	/// Answers whether a blob was stored, and fails when the provider was built
	/// without one, for the same reason [`load_database`](Self::load_database) does.
	///
	/// This is a full round trip against the light client rather than a write,
	/// so call it while the app is alive. From a backgrounding callback treat
	/// it as best effort: nothing keeps a backgrounded app scheduled long
	/// enough to guarantee it finishes. A chain that has finalized nothing yet
	/// stores nothing and answers `false`, rather than replacing a good blob
	/// with one smoldot would discard.
	pub async fn save_database(&self, genesis_hash: Vec<u8>) -> Result<bool, ChainProviderError> {
		self.inner
			.save_database(genesis_from(genesis_hash)?)
			.await
			// Bounded here rather than in an adapter: a foreign store authors
			// this reason, so it is unbounded at the source and crosses the
			// boundary twice.
			.map_err(|error| ChainProviderError::Storage {
				reason: bounded_reason(error.to_string()),
			})
	}

	/// Open a connection to the chain identified by `genesis_hash` (32 bytes);
	/// responses are delivered to `listener` until the connection closes.
	///
	/// On the light client the chain is resolved from the provider's stack or
	/// from the catalog. On a provider with storage, a chain the light client
	/// is not running first resumes from the stored blob: smoldot stops a chain
	/// when its last connection closes, so this is every connect after one. The
	/// store is awaited on the calling thread, which this call blocks, so a
	/// store that needs that thread stalls the connect for 5 s and the chain
	/// starts cold.
	///
	/// On a remote node, a dropped or silent socket ends the connection with
	/// [`ChainCloseReason::StreamEnded`] and nothing reconnects: the host
	/// connects again and replays its subscriptions. A remote node cannot be
	/// connected from a thread that runs tokio tasks, such as the one the
	/// TrUAPI core calls `chain_connect` on.
	pub fn connect(
		&self,
		genesis_hash: Vec<u8>,
		listener: Arc<dyn ChainMessageListener>,
	) -> Result<Arc<ChainConnection>, ChainProviderError> {
		refuse_inside_listener("connect")?;
		let genesis = genesis_from(genesis_hash)?;
		let connect_error = |error: crate::ProviderError| match error {
			crate::ProviderError::TooManyConnections { limit } => too_many_connections(limit),
			other => ChainProviderError::Connect { reason: other.to_string() },
		};
		let connection = match self.routes {
			Routes::LightClient => block_on(async {
				self.inner.load_database_for_connect(genesis).await?;
				self.inner.connect(genesis).await
			})
			.map_err(connect_error)?,
			Routes::RpcNodes => {
				refuse_inside_async_runtime()?;
				let runtime = rpc_runtime()?;
				let connection =
					runtime.block_on(self.inner.connect(genesis)).map_err(connect_error)?;
				Box::new(InRuntime { inner: connection, runtime })
			},
		};
		start_pump(connection, listener)
	}

	/// Watch what the light client is doing on the chain identified by
	/// `genesis_hash` (32 bytes). `listener` receives the current state, then
	/// every change, until the watch is stopped or the chain stops running.
	///
	/// Fails with `NotRunning` when nothing is connected to the chain, so
	/// connect first.
	pub fn watch_lifecycle(
		&self,
		genesis_hash: Vec<u8>,
		listener: Arc<dyn ChainLifecycleListener>,
	) -> Result<Arc<LifecycleWatch>, ChainProviderError> {
		let states = self.inner.lifecycle(genesis_from(genesis_hash)?).map_err(watch_error)?;
		let (states, stop) = futures::stream::abortable(states);
		let pump = pump_watch(
			"lifecycle",
			states,
			{
				let listener = Arc::clone(&listener);
				move |state| listener.on_lifecycle(state)
			},
			move || listener.on_ended(),
		);
		spawn_pump("truapi-lifecycle", pump).map_err(|error| ChainProviderError::Watch {
			reason: format!("could not start the lifecycle pump: {error}"),
		})?;
		Ok(Arc::new(LifecycleWatch { stop }))
	}

	/// Watch the counters and gauges the light client keeps for the chain
	/// identified by `genesis_hash` (32 bytes). `listener` receives a reading
	/// at once, then each next one at least `interval_ms` milliseconds after
	/// `on_metrics` returned, until the watch is stopped or the chain stops
	/// running. An error answer from smoldot, which the smoldot this
	/// crate builds with does not give, ends it too. The watch does not keep the
	/// chain running.
	///
	/// The watch takes a connection slot until `on_ended` fires, and its own
	/// readings count in `jsonrpcRequestsTotal`.
	///
	/// Fails with:
	/// - `IntervalOutOfRange` for an `interval_ms` of 0 or over `i32::MAX`;
	/// - `NotRunning` when nothing is connected to the chain, so connect first;
	/// - `TooManyConnections` when every connection slot is taken.
	pub fn watch_metrics(
		&self,
		genesis_hash: Vec<u8>,
		interval_ms: u32,
		listener: Arc<dyn ChainMetricsListener>,
	) -> Result<Arc<MetricsWatch>, ChainProviderError> {
		let interval = Duration::from_millis(u64::from(interval_ms));
		let readings =
			self.inner.metrics(genesis_from(genesis_hash)?, interval).map_err(watch_error)?;
		let (readings, stop) = futures::stream::abortable(readings);
		let pump = pump_watch(
			"metrics",
			readings,
			{
				let listener = Arc::clone(&listener);
				move |reading| listener.on_metrics(reading)
			},
			move || listener.on_ended(),
		);
		spawn_pump("truapi-metrics", pump).map_err(|error| ChainProviderError::Watch {
			reason: format!("could not start the metrics pump: {error}"),
		})?;
		Ok(Arc::new(MetricsWatch { stop }))
	}
}

/// A watch that could not start, as the foreign caller sees it.
fn watch_error(error: crate::ProviderError) -> ChainProviderError {
	match error {
		crate::ProviderError::NotRunning { genesis } => {
			ChainProviderError::NotRunning { genesis_hash: genesis.to_vec() }
		},
		crate::ProviderError::TooManyConnections { limit } => too_many_connections(limit),
		crate::ProviderError::IntervalOutOfRange => ChainProviderError::IntervalOutOfRange,
		other => ChainProviderError::Watch { reason: other.to_string() },
	}
}

fn too_many_connections(limit: usize) -> ChainProviderError {
	ChainProviderError::TooManyConnections {
		limit: u32::try_from(limit).expect("the connection ceiling is a small constant"),
	}
}

/// A listener callback runs on the pump thread, which is already inside
/// `block_on`; blocking again there is a panic the host cannot catch, and an
/// abort on the shipping profile. Refuse it as an error instead, since
/// reconnecting from `on_closed` is the flow `ChainCloseReason` exists to inform.
fn refuse_inside_listener(method: &str) -> Result<(), ChainProviderError> {
	if PUMPING.get() {
		return Err(ChainProviderError::Connect {
			reason: format!(
				"{method}() cannot be called from a listener callback; call it from another thread"
			),
		});
	}
	Ok(())
}

/// Blocking on the RPC runtime from a thread that already runs tokio tasks is a
/// panic, and an abort on the shipping profile. The TrUAPI core calls a host's
/// `chain_connect` on such a thread, so a host connecting inline from there
/// would take the app down. Refuse it as an error instead.
fn refuse_inside_async_runtime() -> Result<(), ChainProviderError> {
	if tokio::runtime::Handle::try_current().is_ok() {
		return Err(ChainProviderError::Connect {
			reason: "connect() to a remote node cannot be called from a thread that runs async \
			         tasks; call it from another thread"
				.to_string(),
		});
	}
	Ok(())
}

/// Pump `connection`'s responses into `listener` on a thread of its own and
/// hand the host its side of the pipe.
fn start_pump(
	connection: Box<dyn JsonRpcConnection>,
	listener: Arc<dyn ChainMessageListener>,
) -> Result<Arc<ChainConnection>, ChainProviderError> {
	let connection: Arc<dyn JsonRpcConnection> = Arc::from(connection);

	let responses = connection.responses();
	// Weak on purpose: a strong handle here would keep the connection alive
	// forever. `Drop` is what calls `close()`, `close()` is what ends the
	// response stream, and the pump parks on that stream -- so holding a
	// strong reference means the drop that would release it can never run.
	let pumped = Arc::downgrade(&connection);
	spawn_pump("truapi-pump", pump_responses(responses, pumped, listener)).map_err(|error| {
		ChainProviderError::Connect {
			reason: format!("could not start the response pump: {error}"),
		}
	})?;

	Ok(Arc::new(ChainConnection { inner: connection }))
}

/// The WebSocket backend needs an ambient tokio runtime for its handshake,
/// writer task and keepalive timers, and a foreign host has none. One
/// current-thread runtime is driven for the life of the process on a dedicated
/// thread, shared by every RPC connection.
fn rpc_runtime() -> Result<&'static tokio::runtime::Handle, ChainProviderError> {
	static HANDLE: OnceLock<Result<tokio::runtime::Handle, String>> = OnceLock::new();
	HANDLE
		.get_or_init(|| {
			let runtime = tokio::runtime::Builder::new_current_thread()
				.enable_all()
				.build()
				.map_err(|error| error.to_string())?;
			let handle = runtime.handle().clone();
			// `Handle::block_on` cannot drive a current-thread runtime's IO and
			// timer drivers; only this `block_on` does.
			std::thread::Builder::new()
				.name("truapi-rpc".to_string())
				.spawn(move || runtime.block_on(core::future::pending::<()>()))
				.map_err(|error| error.to_string())?;
			Ok(handle)
		})
		.as_ref()
		.map_err(|reason| ChainProviderError::Connect {
			reason: format!("could not start the rpc runtime: {reason}"),
		})
}

/// A WebSocket connection whose response stream is polled from a pump thread.
/// The stream arms tokio timers (the read timeout), which need the runtime's
/// context on whichever thread polls it, so every poll enters it.
struct InRuntime {
	inner: Box<dyn JsonRpcConnection>,
	runtime: &'static tokio::runtime::Handle,
}

impl JsonRpcConnection for InRuntime {
	fn send(&self, request: String) {
		self.inner.send(request);
	}

	fn responses(&self) -> BoxStream<'static, String> {
		let runtime = self.runtime;
		let mut responses = self.inner.responses();
		futures::stream::poll_fn(move |cx| {
			let _context = runtime.enter();
			responses.poll_next_unpin(cx)
		})
		.boxed()
	}

	fn close(&self) {
		self.inner.close();
	}
}

/// Run `pump` to completion on a thread of its own, where foreign listener
/// callbacks are made.
///
/// Named for crash reports, and fallible: under EAGAIN the unnamed
/// `thread::spawn` panics, which the callers have a `Result` to avoid.
fn spawn_pump(name: &str, pump: impl Future<Output = ()> + Send + 'static) -> std::io::Result<()> {
	std::thread::Builder::new()
		.name(name.to_string())
		.spawn(move || {
			// Entered here, not inside the pump: the guard must outlive the
			// future, because dropping its listener releases the foreign object
			// and runs its destructor on this thread, still inside `block_on`.
			let _pumping = PumpGuard::enter();
			block_on(pump)
		})
		.map(drop)
}

/// Hand each of `items` to `deliver` until the stream ends or a delivery
/// fails, then drop `items` and tell the listener the watch ended through
/// `end`. Dropping first is what lets a metrics watch's slot be free by the
/// time the listener hears. `watch` names the watch in the log.
async fn pump_watch<T>(
	watch: &'static str,
	mut items: impl futures::Stream<Item = T> + Unpin,
	deliver: impl Fn(T) -> Result<(), ChainProviderError>,
	end: impl FnOnce() -> Result<(), ChainProviderError>,
) {
	while let Some(item) = items.next().await {
		if let Err(error) = deliver(item) {
			tracing::warn!(%error, watch, "watch listener failed; ending the watch");
			break;
		}
	}
	drop(items);
	if let Err(error) = end() {
		tracing::warn!(%error, watch, "watch listener failed on end");
	}
}

/// A live watch on one chain's lifecycle. Dropping it stops the watch.
#[derive(uniffi::Object)]
pub struct LifecycleWatch {
	stop: futures::stream::AbortHandle,
}

#[uniffi::export]
impl LifecycleWatch {
	/// Stop the watch; the listener's `on_ended` fires once the pump notices.
	///
	/// Not named `close`, for the reason [`ChainConnection::disconnect`] gives.
	pub fn stop(&self) {
		self.stop.abort();
	}
}

impl Drop for LifecycleWatch {
	fn drop(&mut self) {
		self.stop.abort();
	}
}

/// A live watch on one chain's metrics. Dropping it stops the watch.
#[derive(uniffi::Object)]
pub struct MetricsWatch {
	stop: futures::stream::AbortHandle,
}

#[uniffi::export]
impl MetricsWatch {
	/// Stop the watch; the listener's `on_ended` fires once the pump notices,
	/// and the watch's connection slot is free by then.
	///
	/// Not named `close`, for the reason [`ChainConnection::disconnect`] gives.
	pub fn stop(&self) {
		self.stop.abort();
	}
}

impl Drop for MetricsWatch {
	fn drop(&mut self) {
		self.stop.abort();
	}
}

/// Deliver a connection's responses to its listener until the stream ends or
/// the listener fails.
///
/// A failing listener closes the connection: the response stream is take-once,
/// so it cannot be pumped again, and leaving the handle open would queue every
/// later send against a receiver that is gone. `on_closed` fires either way,
/// after the connection is closed, and names which of the two stopped the pump.
/// See [`ChainCloseReason`] for what that does and does not tell a host.
async fn pump_responses(
	mut responses: BoxStream<'static, String>,
	connection: Weak<dyn JsonRpcConnection>,
	listener: Arc<dyn ChainMessageListener>,
) {
	let _pumping = PumpGuard::enter();
	let mut reason = ChainCloseReason::StreamEnded;
	while let Some(message) = responses.next().await {
		if let Err(error) = listener.on_message(message) {
			tracing::warn!(%error, "chain listener failed; closing the connection");
			if let Some(connection) = connection.upgrade() {
				connection.close();
			}
			// Load-bearing, not redundant with the `From` impl: a listener that
			// throws a *declared* `ChainProviderError` is lifted by uniffi directly,
			// never crossing that impl, so this is the only bound on that path.
			reason = ChainCloseReason::ListenerFailed { reason: bounded_display(&error) };
			break;
		}
	}
	if let Err(error) = listener.on_closed(reason) {
		tracing::warn!(%error, "chain listener failed on close");
	}
}

/// A live JSON-RPC connection: a raw string pipe to one chain.
#[derive(uniffi::Object)]
pub struct ChainConnection {
	inner: Arc<dyn JsonRpcConnection>,
}

#[cfg(all(test, feature = "networks"))]
mod tests;

#[uniffi::export]
impl ChainConnection {
	/// Queue a JSON-RPC request string.
	pub fn send(&self, request: String) {
		self.inner.send(request);
	}

	/// Close the connection; the listener's `on_closed` fires once the stream
	/// ends.
	///
	/// NOT named `close`: uniffi's generated Kotlin object already implements
	/// `AutoCloseable.close()` for handle disposal, so an exported `close`
	/// produces two methods with the same signature and the module does not
	/// compile ("Conflicting overloads").
	pub fn disconnect(&self) {
		self.inner.close();
	}
}
