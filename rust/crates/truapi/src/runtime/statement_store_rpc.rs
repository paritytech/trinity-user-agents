//! Runtime helper for People-chain statement-store JSON-RPC.
//!
//! Statement subscriptions open their own host RPC connection for their
//! lifetime instead of riding the shared
//! [`crate::chain_runtime::ChainRuntime`] chainHead runtime. If a host shares
//! same-topic statement subscriptions on one upstream connection, the host
//! broker must fan out and ref-count same-upstream-token notifications.
//!
//! Submissions and the allowance paths carry no statement subscription, so
//! they share the [`ChainRuntime`]'s People-chain connection.

use std::sync::Arc;

use core::{future::Future, time::Duration};
use futures::{
	channel::oneshot,
	stream::{self, BoxStream, Stream, StreamExt},
};
use serde_json::{Value, json};

use crate::platform::{JsonRpcConnection, Platform, ProviderError};
use subxt_rpcs::{
	RpcClient,
	client::{RpcSubscription, rpc_params},
};
use thiserror::Error;
use tracing::warn;
use truapi::{CancellationToken, latest};

use crate::{
	Spawner,
	chain_runtime::{
		ChainRuntime, RuntimeFailure, RuntimeFailureKind, retry_while_halted, rpc_failure,
	},
	host_logic::statement_store::{
		NewStatements, SUBMIT_STATEMENT_METHOD, SUBSCRIBE_STATEMENT_METHOD, StatementBatches,
		StatementStoreApi, StatementWatchError, TopicFilter, TopicFilterKind,
		UNSUBSCRIBE_STATEMENT_METHOD, hex_topic, parse_new_statements_result,
		validated_topic_filter,
	},
	host_rpc_client::HostRpcClient,
	stream_extensions::StreamExtensions as _,
	time::RealTimer,
};

#[cfg(test)]
mod live_people;

#[cfg(test)]
pub use live_people::{LIVE_WAIT, LivePeopleStatements};

/// One attempt plus ten retries, 2 s apart, matching the native iOS and Android hosts.
const SSO_NO_ALLOWANCE_RETRY_ATTEMPTS: usize = 11;
#[cfg(not(test))]
const SSO_NO_ALLOWANCE_RETRY_DELAY: Duration = Duration::from_secs(2);
#[cfg(test)]
const SSO_NO_ALLOWANCE_RETRY_DELAY: Duration = Duration::from_millis(1);

/// Error opening a statement-store RPC client over the host platform.
#[derive(Debug, Error)]
pub enum StatementStoreRpcClientError {
	/// The host failed to open a People-chain JSON-RPC connection.
	#[error("{label} connect failed: {error:?}")]
	Connect {
		/// Operation label requesting the connection.
		label: &'static str,
		/// Chain provider error.
		error: ProviderError,
	},
	/// The pooled People-chain connection could not be opened, or a
	/// connection did not pass the genesis check. Kind `Unavailable` means
	/// the People chain could not be reached or stayed halted.
	#[error(transparent)]
	Chain(#[from] RuntimeFailure),
}

impl StatementStoreRpcClientError {
	/// Whether the People chain could not be reached.
	///
	/// Opening the client may then be tried again: the node could not be
	/// dialled, hung up, stayed silent or stayed halted.
	pub fn is_unreachable(&self) -> bool {
		match self {
			Self::Connect { error, .. } => {
				matches!(error, ProviderError::Handshake { .. } | ProviderError::Transport { .. })
			},
			Self::Chain(failure) => failure.kind() == RuntimeFailureKind::Unavailable,
		}
	}
}

/// Why a statement submission failed.
#[derive(Debug, Error, PartialEq)]
pub enum StatementSubmitError {
	/// No verdict from the store. Kind `Unavailable` means the People chain was
	/// unreachable.
	#[error(transparent)]
	Chain(#[from] RuntimeFailure),
	/// The store answered without accepting the statement.
	#[error("statement_submit not accepted: {0}")]
	Rejected(Value),
}

impl StatementSubmitError {
	/// Whether the store rejected the statement because its signer has no
	/// allowance yet.
	pub fn is_no_allowance(&self) -> bool {
		matches!(self, Self::Rejected(answer) if answer["reason"] == "noAllowance")
	}

	/// Whether the statement reached nobody, so it may be sent again: the
	/// People chain was unreachable, or a light client could not verify capacity
	/// or find a peer to take it.
	pub fn is_unreachable(&self) -> bool {
		self.was_not_broadcast() ||
			matches!(self, Self::Chain(failure) if failure.kind() == RuntimeFailureKind::Unavailable)
	}

	/// Whether nothing was broadcast, so it may be sent again.
	///
	/// An unavailable allowance proof stops the light provider before gossip.
	/// smoldot uses one error code for all statement-store failures, so its
	/// no-peer failures are identified by message.
	pub fn was_not_broadcast(&self) -> bool {
		if let Self::Rejected(answer) = self {
			return answer["status"] == "unknown" && answer["reason"] == "allowanceUnavailable";
		}
		let Self::Chain(failure) = self else {
			return false;
		};
		let reason = failure.to_string();
		NO_PEER_MESSAGES.iter().any(|message| reason.contains(message))
	}
}

/// People-chain statement-store RPC client factory.
#[derive(Clone)]
pub struct StatementStoreRpc {
	platform: Arc<dyn Platform>,
	people_chain_genesis_hash: [u8; 32],
	spawner: Spawner,
	chain: ChainRuntime,
}

impl StatementStoreRpc {
	/// Build a helper that opens subscription connections through
	/// `platform` and sends requests over `chain`'s pooled connection.
	pub fn new(
		platform: Arc<dyn Platform>,
		chain: ChainRuntime,
		people_chain_genesis_hash: [u8; 32],
		spawner: Spawner,
	) -> Self {
		Self { platform, people_chain_genesis_hash, spawner, chain }
	}

	/// Open a People-chain RPC client already scoped to its genesis hash, for
	/// the native allowance paths that key the chain-context cache by it.
	pub async fn chain_client(
		&self,
		label: &'static str,
	) -> Result<crate::runtime::statement_allowance::ChainClient, StatementStoreRpcClientError> {
		Ok(crate::runtime::statement_allowance::ChainClient::new(
			crate::runtime::statement_allowance::rpc::RpcClient::new(RpcClient::new(
				self.request_client(label).await?,
			)),
			self.people_chain_genesis_hash,
		))
	}

	/// Open a statement-store RPC client over its own host-provided
	/// People-chain connection, for statement subscriptions.
	///
	/// The connection passes the pooled connections' genesis check first,
	/// which waits out a halted chain. Drop the future to stop waiting.
	pub async fn client(
		&self,
		label: &'static str,
	) -> Result<RpcClient, StatementStoreRpcClientError> {
		let connection = self.connect(label).await?;
		self.checked_client(HostRpcClient::new(connection, self.spawner.clone())).await
	}

	/// Like [`Self::client`], with every request id starting with
	/// `request_id_prefix`, so a host can tell this traffic apart.
	pub async fn client_with_request_id_prefix(
		&self,
		label: &'static str,
		request_id_prefix: &'static str,
	) -> Result<RpcClient, StatementStoreRpcClientError> {
		let connection = self.connect(label).await?;
		self.checked_client(HostRpcClient::with_request_id_prefix(
			connection,
			self.spawner.clone(),
			request_id_prefix,
		))
		.await
	}

	async fn checked_client(
		&self,
		rpc_client: HostRpcClient,
	) -> Result<RpcClient, StatementStoreRpcClientError> {
		self.chain.check_genesis(self.people_chain_genesis_hash, &rpc_client).await?;
		Ok(RpcClient::new(rpc_client))
	}

	/// Submit a SCALE-encoded statement and wait for the JSON-RPC ack.
	pub async fn submit(
		&self,
		statement: &[u8],
		label: &'static str,
	) -> Result<(), StatementSubmitError> {
		self.submit_once(statement, label).await.map(drop)
	}

	/// Submit an SSO statement, tolerating the short propagation window after
	/// an allowance registration is included but not yet visible to the
	/// Statement Store RPC backend.
	pub async fn submit_sso(
		&self,
		statement: &[u8],
		label: &'static str,
	) -> Result<(), StatementSubmitError> {
		self.submit_reporting(statement, label).await.map(drop)
	}

	/// Submit a statement as [`Self::submit_sso`] does, and report how far it
	/// got.
	pub async fn submit_reporting(
		&self,
		statement: &[u8],
		label: &'static str,
	) -> Result<latest::RemoteStatementStoreSubmitResponse, StatementSubmitError> {
		retry_until_allowance_visible(label, || self.submit_once(statement, label)).await
	}

	async fn submit_once(
		&self,
		statement: &[u8],
		label: &'static str,
	) -> Result<latest::RemoteStatementStoreSubmitResponse, StatementSubmitError> {
		let rpc_client = self.request_client(label).await?;
		submit(&RpcClient::new(rpc_client), statement).await
	}

	/// Submit a SCALE-encoded statement whose answer no caller acts on, sending
	/// it again while it reached nobody.
	///
	/// A light client answers without broadcasting when it cannot read the
	/// signer's allowance, so the answer is read here: a statement sent without
	/// reading it would be lost with nobody told.
	pub async fn submit_until_sent(
		&self,
		statement: &[u8],
		label: &'static str,
	) -> Result<(), StatementSubmitError> {
		retry_while_halted(
			|| self.submit_once(statement, label),
			StatementSubmitError::was_not_broadcast,
			&RealTimer,
			&CancellationToken::default(),
		)
		.await
		.map(drop)
	}

	async fn request_client(&self, label: &'static str) -> Result<HostRpcClient, RuntimeFailure> {
		self.chain.rpc_client(label, &self.people_chain_genesis_hash).await
	}

	/// Dials People through the host, in a task of its own. A caller that gives
	/// up while the host dials leaves nobody to take the connection, so the
	/// task closes one that arrives after its caller went, and does not dial
	/// for a caller gone before it starts.
	///
	/// A dial the host never answers keeps its task, one per caller that gave
	/// up on it: a task that stopped waiting could not close what the host
	/// hands over later.
	async fn connect(
		&self,
		label: &'static str,
	) -> Result<Arc<dyn JsonRpcConnection>, StatementStoreRpcClientError> {
		let (hand_over, handed_over) = oneshot::channel();
		let platform = self.platform.clone();
		let genesis_hash = self.people_chain_genesis_hash;
		self.spawner.spawn(async move {
			if hand_over.is_canceled() {
				return;
			}
			let connected = platform.connect(genesis_hash).await;
			if let Err(Ok(connection)) = hand_over.send(connected) {
				connection.close();
			}
		});
		let connected = handed_over.await.unwrap_or_else(|_| {
			Err(ProviderError::Host { reason: "the dial ended without an answer".to_string() })
		});
		connected
			.map(Arc::from)
			.map_err(|error| StatementStoreRpcClientError::Connect { label, error })
	}
}

#[async_trait::async_trait]
impl StatementStoreApi for StatementStoreRpc {
	async fn start_statement_watch(
		&self,
		filter: TopicFilter,
	) -> Result<StatementBatches, StatementWatchError> {
		let (kind, topics) =
			validated_topic_filter(filter).map_err(StatementWatchError::NotStarted)?;
		let rpc_client = self
			.client("statement-watch")
			.await
			.map_err(|error| StatementWatchError::NotStarted(error.to_string()))?;
		start_statement_watch_over(&rpc_client, kind, &topics).await
	}
}

/// Starts watching the statements `kind` and `topics` match over
/// `rpc_client`, as [`StatementStoreApi::start_statement_watch`] describes.
async fn start_statement_watch_over(
	rpc_client: &RpcClient,
	kind: TopicFilterKind,
	topics: &[[u8; 32]],
) -> Result<StatementBatches, StatementWatchError> {
	let subscription = subscribe(rpc_client, kind, topics)
		.await
		.map_err(|error| StatementWatchError::NotStarted(rpc_error_message(error)))?;
	let subscription_id = subscription
		.subscription_id()
		.map(ToString::to_string)
		.ok_or_else(|| StatementWatchError::NotStarted("the subscription has no id".to_owned()))?;
	let pages =
		subscription.map(move |notification| parse_statement_page(&subscription_id, notification));
	Ok(backlog_then_live_batches(pages).take_until_inclusive(Result::is_err))
}

/// Joins every page up to and including the first with `remaining == Some(0)`
/// into one batch, then passes each later page on as its own batch. An `Err`
/// passes on as it is.
fn backlog_then_live_batches<E: Send + 'static>(
	pages: impl Stream<Item = Result<NewStatements, E>> + Send + 'static,
) -> BoxStream<'static, Result<Vec<Vec<u8>>, E>> {
	let state = SubscriptionState::CollectingInitial(Vec::new());
	let batching = BatchedPages { pages: pages.boxed(), state };
	stream::unfold(batching, BatchedPages::next_batch).boxed()
}

/// Where a subscription is in delivering its statements.
enum SubscriptionState {
	/// Collecting the statements already stored, joined so far.
	CollectingInitial(Vec<Vec<u8>>),
	/// The stored statements are delivered; each page is new statements.
	WatchingUpdates,
}

/// A subscription's pages, and where it is in delivering them.
struct BatchedPages<E> {
	pages: BoxStream<'static, Result<NewStatements, E>>,
	state: SubscriptionState,
}

/// The state after one page, and the batch that page completed, if any.
struct PageOutcome<E> {
	state: SubscriptionState,
	batch: Option<Result<Vec<Vec<u8>>, E>>,
}

impl<E> BatchedPages<E> {
	/// The next batch, with the pages that yield the ones after it, or `None`
	/// once the pages end.
	async fn next_batch(mut self) -> Option<(Result<Vec<Vec<u8>>, E>, Self)> {
		loop {
			let page = self.pages.next().await?;
			let state = core::mem::replace(&mut self.state, SubscriptionState::WatchingUpdates);
			let outcome = take_page(state, page);
			self.state = outcome.state;
			if let Some(batch) = outcome.batch {
				return Some((batch, self));
			}
		}
	}
}

/// Adds `page` to the initial statements while they are being collected, and
/// makes a batch of them once `page` completes them, or of `page` alone after
/// that.
fn take_page<E>(state: SubscriptionState, page: Result<NewStatements, E>) -> PageOutcome<E> {
	let page = match page {
		Ok(page) => page,
		Err(error) => return PageOutcome { state, batch: Some(Err(error)) },
	};
	let SubscriptionState::CollectingInitial(mut initial) = state else {
		let batch = Some(Ok(page.statements));
		return PageOutcome { state: SubscriptionState::WatchingUpdates, batch };
	};
	initial.extend(page.statements);
	if page.remaining == Some(0) {
		return PageOutcome { state: SubscriptionState::WatchingUpdates, batch: Some(Ok(initial)) };
	}
	PageOutcome { state: SubscriptionState::CollectingInitial(initial), batch: None }
}

/// The page a statement subscription notification carries.
fn parse_statement_page(
	subscription_id: &str,
	notification: Result<Value, subxt_rpcs::Error>,
) -> Result<NewStatements, StatementWatchError> {
	let value = notification
		.map_err(|error| StatementWatchError::Subscription(rpc_error_message(error)))?;
	parse_new_statements_result(subscription_id.to_string(), &value)
		.map_err(StatementWatchError::MalformedPage)
}

/// Subscribe to statements matching the requested topic filter.
pub async fn subscribe(
	rpc_client: &RpcClient,
	kind: TopicFilterKind,
	topics: &[[u8; 32]],
) -> Result<RpcSubscription<Value>, subxt_rpcs::Error> {
	rpc_client
		.subscribe::<Value>(
			SUBSCRIBE_STATEMENT_METHOD,
			rpc_params![filter(kind, topics)],
			UNSUBSCRIBE_STATEMENT_METHOD,
		)
		.await
}

/// Subscribe to statements matching every topic.
pub async fn subscribe_match_all(
	rpc_client: &RpcClient,
	topics: &[[u8; 32]],
) -> Result<RpcSubscription<Value>, subxt_rpcs::Error> {
	subscribe(rpc_client, TopicFilterKind::MatchAll, topics).await
}

/// Submit a SCALE-encoded statement and report how far it got.
///
/// `statement_submit` returns an RPC error only for internal failures; a
/// rejected or invalid statement (e.g. `NoAllowance`, `BadProof`) comes back as
/// `Ok(SubmitResult)`. Treat only `new`/`known` as success. The light provider
/// checks best-block allowance before gossip; `unknown`/`allowanceUnavailable`
/// means it could not read verified capacity and did not broadcast. It remains
/// an error, classified as unsent for the existing SSO retry paths.
///
/// A node answers `new`/`known` for a statement its store holds. The light
/// provider marks its own `new`/`known` as [`UNVERIFIED_RETENTION`]: the
/// statement went to its peers and no store answered for it.
pub async fn submit(
	rpc_client: &RpcClient,
	statement: &[u8],
) -> Result<latest::RemoteStatementStoreSubmitResponse, StatementSubmitError> {
	let result = rpc_client
		.request::<Value>(
			SUBMIT_STATEMENT_METHOD,
			rpc_params![format!("0x{}", hex::encode(statement))],
		)
		.await
		.map_err(|error| rpc_failure(SUBMIT_STATEMENT_METHOD, error))?;
	match result.get("status").and_then(Value::as_str) {
		Some("new" | "known") if result["retention"] == UNVERIFIED_RETENTION => {
			Ok(latest::RemoteStatementStoreSubmitResponse::Broadcast)
		},
		Some("new" | "known") => Ok(latest::RemoteStatementStoreSubmitResponse::Stored),
		_ => Err(StatementSubmitError::Rejected(result)),
	}
}

/// Value of the `retention` field the light provider adds to a
/// `statement_submit` result for a statement it only broadcast.
const UNVERIFIED_RETENTION: &str = "unverified";

pub async fn submit_sso(
	rpc_client: &RpcClient,
	statement: &[u8],
	label: &'static str,
) -> Result<(), StatementSubmitError> {
	retry_until_allowance_visible(label, || submit(rpc_client, statement)).await.map(drop)
}

/// Run `submit` until it succeeds, fails with anything but `noAllowance`, or
/// runs out of attempts.
async fn retry_until_allowance_visible<SubmitFn, SubmitFuture, Submitted>(
	label: &'static str,
	submit: SubmitFn,
) -> Result<Submitted, StatementSubmitError>
where
	SubmitFn: Fn() -> SubmitFuture,
	SubmitFuture: Future<Output = Result<Submitted, StatementSubmitError>>,
{
	for attempt in 1..=SSO_NO_ALLOWANCE_RETRY_ATTEMPTS {
		match submit().await {
			Ok(submitted) => return Ok(submitted),
			Err(error) if error.is_no_allowance() && attempt < SSO_NO_ALLOWANCE_RETRY_ATTEMPTS => {
				warn!(
					label,
					attempt,
					max_attempts = SSO_NO_ALLOWANCE_RETRY_ATTEMPTS,
					"SSO allowance not visible yet; retrying statement submission"
				);
				futures_timer::Delay::new(SSO_NO_ALLOWANCE_RETRY_DELAY).await;
			},
			Err(error) => return Err(error),
		}
	}
	unreachable!("the bounded SSO submit loop always returns")
}

/// Parts of smoldot's messages for a statement that reached no peer
/// (`StatementSubmitError::NotSent` in smoldot-light's statement service).
const NO_PEER_MESSAGES: [&str; 2] =
	["No connected peers to broadcast the statement", "connected peers accepted the statement"];

/// Statement-store topic filter encoded as JSON-RPC params.
fn filter(kind: TopicFilterKind, topics: &[[u8; 32]]) -> Value {
	let topics = topics.iter().map(hex_topic).collect::<Vec<_>>();
	match kind {
		TopicFilterKind::MatchAll => json!({ "matchAll": topics }),
		TopicFilterKind::MatchAny => json!({ "matchAny": topics }),
	}
}

/// Human-readable JSON-RPC error message, preserving user error text when
/// provided by the remote endpoint.
fn rpc_error_message(error: subxt_rpcs::Error) -> String {
	match error {
		subxt_rpcs::Error::User(error) => error.message,
		other => other.to_string(),
	}
}

#[cfg(test)]
mod tests;
