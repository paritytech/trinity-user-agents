//! Host-backed JSON-RPC helpers for statement-store allowance registration.

use core::time::Duration;
use std::collections::HashMap;

use futures::{FutureExt, pin_mut};
use serde_json::{Value, json};
use subxt::utils::H256;
#[cfg(not(target_arch = "wasm32"))]
use subxt_rpcs::client::RpcClient as NativeRpcClient;
use subxt_rpcs::{
	RpcClient as HostRpcClient,
	client::{RpcParams, rpc_params},
	methods::legacy::TransactionStatus,
};
use thiserror::Error;

use super::StatementAllowanceError;
use crate::chain_runtime::{
	At, ChainRuntime, FollowHub, HubError, Lease, RunError, RuntimeFailure,
};

/// Timeout for an allowance registration extrinsic to reach a block.
const SUBMIT_TIMEOUT: Duration = Duration::from_mins(2);

/// Error from the native JSON-RPC surface used by allowance allocation.
#[derive(Debug, Error)]
pub enum RpcError {
	/// Opening a direct RPC URL failed.
	#[error("connect {url}: {source}")]
	Connect {
		/// RPC URL.
		url: String,
		/// RPC failure.
		#[source]
		source: subxt_rpcs::Error,
	},
	/// JSON-RPC request failed.
	#[error("{method}: {source}")]
	Request {
		/// RPC method.
		method: String,
		/// RPC failure.
		#[source]
		source: subxt_rpcs::Error,
	},
	/// A read through the chain's follow hub failed.
	#[error("follow hub read: {0}")]
	Hub(HubError),
	/// RPC params were not supplied as a JSON array.
	#[error("RPC params must be a JSON array")]
	ParamsNotArray,
	/// Encoding one JSON-RPC param failed.
	#[error("RPC param encode failed: {0}")]
	ParamEncode(#[source] subxt_rpcs::Error),
	/// `state_call` did not return a hex string.
	#[error("state_call returned non-string")]
	RuntimeCallNotString,
	/// `state_getStorage` returned invalid hex.
	#[error("decode hex storage value: {0}")]
	StorageHex(#[source] hex::FromHexError),
	/// `chain_getFinalizedHead` did not return a hash string.
	#[error("chain_getFinalizedHead returned non-string")]
	FinalizedHeadNotString,
	/// `chain_getBlockHash` without a height did not return a hash string.
	#[error("chain_getBlockHash returned non-string")]
	BestHeadNotString,
	/// Extrinsic status subscription ended before inclusion.
	#[error("author_submitAndWatchExtrinsic subscription ended")]
	SubmitSubscriptionEnded,
	/// Extrinsic status subscription timed out before inclusion.
	#[error("timed out waiting for author_submitAndWatchExtrinsic inclusion")]
	SubmitTimeout,
	/// Extrinsic status subscription yielded a terminal rejection status.
	#[error("extrinsic {status}")]
	ExtrinsicRejected {
		/// Terminal status key.
		status: String,
	},
}

/// Thin adapter matching the allowance allocator's minimal RPC surface.
///
/// A client the core builds with [`Self::on_chain`] reads through the chain's
/// follow hub. Any other sends each read to its node as a legacy request.
#[derive(Clone)]
pub struct RpcClient {
	inner: HostRpcClient,
	chain: Option<(ChainRuntime, H256)>,
}

impl RpcClient {
	/// Open a JSON-RPC connection to `url`.
	///
	/// Native only. A browser cannot dial a URL from Rust; there the host
	/// supplies the connection and the client is built with [`Self::new`].
	#[cfg(not(target_arch = "wasm32"))]
	pub async fn connect(url: &str) -> Result<Self, StatementAllowanceError> {
		let inner = NativeRpcClient::from_insecure_url(url)
			.await
			.map_err(|err| RpcError::Connect { url: url.to_string(), source: err })?;
		Ok(Self { inner, chain: None })
	}

	/// Wrap a platform-backed Subxt RPC client.
	pub fn new(inner: HostRpcClient) -> Self {
		Self { inner, chain: None }
	}

	/// A client of the chain with `genesis` on `runtime`, which reads through
	/// the chain's follow hub and submits over the core connection.
	pub async fn on_chain(
		runtime: &ChainRuntime,
		label: &'static str,
		genesis: [u8; 32],
	) -> Result<Self, RuntimeFailure> {
		let inner = HostRpcClient::new(runtime.rpc_client(label, &genesis).await?);
		Ok(Self { inner, chain: Some((runtime.clone(), H256(genesis))) })
	}

	/// Whether reads go through the chain's follow hub.
	pub(super) fn reads_on_hub(&self) -> bool {
		self.chain.is_some()
	}

	/// The chain's follow hub, for a client that reads through it.
	async fn hub(&self) -> Result<Option<FollowHub>, StatementAllowanceError> {
		let Some((runtime, genesis)) = &self.chain else { return Ok(None) };
		let hub = runtime.follow_hub(*genesis).await;
		Ok(Some(hub.map_err(|failure| RpcError::Hub(HubError::Failed(failure.to_string())))?))
	}

	/// What `op` reads on a lease of `at`. `None` for a client that does not
	/// read through the hub, and for a block the hub no longer pins.
	async fn leased<T, F, Fut>(&self, at: At, op: F) -> Result<Option<T>, StatementAllowanceError>
	where
		F: FnMut(Lease) -> Fut + Send,
		Fut: Future<Output = Result<T, HubError>> + Send,
	{
		let Some(hub) = self.hub().await? else { return Ok(None) };
		match hub.run(at, op).await {
			Ok(read) => Ok(Some(read)),
			Err(RunError::Hub(HubError::UnknownBlock)) => Ok(None),
			Err(RunError::Hub(error) | RunError::Op(error)) => Err(RpcError::Hub(error).into()),
		}
	}

	/// The number of the best block the follow hub reports, for a client that
	/// reads through it.
	pub(super) async fn hub_best_number(&self) -> Result<Option<u64>, StatementAllowanceError> {
		let Some(hub) = self.hub().await? else { return Ok(None) };
		Ok(Some(hub.current().await.map_err(RpcError::Hub)?.best.number))
	}

	/// The SCALE encoded result of the runtime API `function` at the current
	/// best block.
	pub async fn runtime_call(
		&self,
		function: &str,
		args: &[u8],
	) -> Result<Vec<u8>, StatementAllowanceError> {
		let on_lease = |lease: Lease| async move { lease.call(function, args).await };
		if let Some(output) = self.leased(At::Best, on_lease).await? {
			return Ok(output);
		}
		let args = format!("0x{}", hex::encode(args));
		match self.call("state_call", json!([function, args])).await? {
			Value::String(output) => decode_hex(&output),
			_ => Err(RpcError::RuntimeCallNotString.into()),
		}
	}

	/// Call `method` with JSON-array `params`, returning the result value.
	pub async fn call(
		&self,
		method: &str,
		params: Value,
	) -> Result<Value, StatementAllowanceError> {
		self.inner
			.request(method, value_to_params(params)?)
			.await
			.map_err(|err| RpcError::Request { method: method.to_string(), source: err }.into())
	}

	/// The raw value of `key` at the current best block, or `None` if absent.
	pub async fn get_storage(
		&self,
		key: &[u8],
	) -> Result<Option<Vec<u8>>, StatementAllowanceError> {
		self.get_storage_maybe_at(key, None).await
	}

	/// The raw value of `key` at block `at`, or `None` if absent.
	pub async fn get_storage_at(
		&self,
		key: &[u8],
		at: &str,
	) -> Result<Option<Vec<u8>>, StatementAllowanceError> {
		self.get_storage_maybe_at(key, Some(at)).await
	}

	async fn get_storage_maybe_at(
		&self,
		key: &[u8],
		at: Option<&str>,
	) -> Result<Option<Vec<u8>>, StatementAllowanceError> {
		let block = match at {
			Some(at) => at.parse().ok().map(At::Hash),
			None => Some(At::Best),
		};
		if let Some(block) = block {
			let on_lease = |lease: Lease| async move { lease.storage(vec![key.to_vec()]).await };
			if let Some(values) = self.leased(block, on_lease).await? {
				return Ok(values.into_iter().next().flatten());
			}
		}
		let key_hex = format!("0x{}", hex::encode(key));
		let params = match at {
			Some(at) => rpc_params![key_hex, at],
			None => rpc_params![key_hex],
		};
		match self.inner.request::<Value>("state_getStorage", params).await.map_err(|err| {
			RpcError::Request { method: "state_getStorage".to_string(), source: err }
		})? {
			Value::String(hex_value) => Ok(Some(decode_hex(&hex_value)?)),
			_ => Ok(None),
		}
	}

	/// Each key's raw value at the current best block, in the order asked,
	/// `None` where the key is absent.
	///
	/// One read for the whole set. Scanning a slot table key by key costs a
	/// round trip per slot, which dominates everything else the scan does.
	pub async fn get_storage_many(
		&self,
		keys: &[Vec<u8>],
	) -> Result<Vec<Option<Vec<u8>>>, StatementAllowanceError> {
		if keys.is_empty() {
			return Ok(Vec::new());
		}
		let on_lease = |lease: Lease| async move { lease.storage(keys.to_vec()).await };
		if let Some(values) = self.leased(At::Best, on_lease).await? {
			return Ok(values);
		}
		let hex_keys: Vec<String> =
			keys.iter().map(|key| format!("0x{}", hex::encode(key))).collect();
		let response = self
			.inner
			.request::<Value>("state_queryStorageAt", rpc_params![hex_keys.clone()])
			.await
			.map_err(|err| RpcError::Request {
				method: "state_queryStorageAt".to_string(),
				source: err,
			})?;
		// `[{ block, changes: [[key, value|null], ..] }]`, and the changes are not
		// required to come back in the order asked, so index them by key.
		let mut found: HashMap<&str, &str> = HashMap::new();
		let changes = response
			.as_array()
			.and_then(|blocks| blocks.first())
			.and_then(|block| block.get("changes"))
			.and_then(Value::as_array);
		for change in changes.into_iter().flatten() {
			let Some(pair) = change.as_array() else {
				continue;
			};
			if let [Value::String(key), Value::String(value)] = pair.as_slice() {
				found.insert(key.as_str(), value.as_str());
			}
		}
		hex_keys
			.iter()
			.map(|key| match found.get(key.as_str()) {
				Some(value) => decode_hex(value).map(Some),
				None => Ok(None),
			})
			.collect()
	}

	/// Hash of the latest finalized block.
	pub async fn finalized_head(&self) -> Result<String, StatementAllowanceError> {
		if let Some(hub) = self.hub().await? {
			return Ok(format!("{:?}", hub.finalized().await.map_err(RpcError::Hub)?.hash));
		}
		let value = self.call("chain_getFinalizedHead", json!([])).await?;
		value
			.as_str()
			.map(str::to_owned)
			.ok_or_else(|| RpcError::FinalizedHeadNotString.into())
	}

	/// Hash of the node's best block.
	pub async fn best_head(&self) -> Result<String, StatementAllowanceError> {
		if let Some(hub) = self.hub().await? {
			return Ok(format!("{:?}", hub.current().await.map_err(RpcError::Hub)?.best.hash));
		}
		let value = self.call("chain_getBlockHash", json!([])).await?;
		value
			.as_str()
			.map(str::to_owned)
			.ok_or_else(|| RpcError::BestHeadNotString.into())
	}

	/// Submit an extrinsic and wait for `inBlock` or `finalized`; returns the block hash.
	pub async fn submit_and_watch(
		&self,
		extrinsic: &[u8],
	) -> Result<String, StatementAllowanceError> {
		let extrinsic_hex = format!("0x{}", hex::encode(extrinsic));
		let mut subscription = self
			.inner
			.subscribe::<TransactionStatus<String>>(
				"author_submitAndWatchExtrinsic",
				rpc_params![extrinsic_hex],
				"author_unwatchExtrinsic",
			)
			.await
			.map_err(|err| RpcError::Request {
				method: "author_submitAndWatchExtrinsic".to_string(),
				source: err,
			})?;
		let timeout = futures_timer::Delay::new(SUBMIT_TIMEOUT).fuse();
		pin_mut!(timeout);

		loop {
			let next = subscription.next().fuse();
			pin_mut!(next);
			let status = futures::select! {
				item = next => item.ok_or_else(|| {
					RpcError::SubmitSubscriptionEnded
				})?.map_err(|err| RpcError::Request {
					method: "author_submitAndWatchExtrinsic".to_string(),
					source: err,
				})?,
				() = timeout => return Err(RpcError::SubmitTimeout.into()),
			};
			tracing::debug!(?status, "allowance extrinsic status");
			match extrinsic_status(status) {
				ExtrinsicStatus::Included(hash) => return Ok(hash),
				ExtrinsicStatus::Rejected(reason) => {
					return Err(RpcError::ExtrinsicRejected { status: reason.to_owned() }.into());
				},
				ExtrinsicStatus::Pending => {},
			}
		}
	}
}

#[derive(Debug, PartialEq)]
enum ExtrinsicStatus {
	Included(String),
	Rejected(&'static str),
	Pending,
}

fn extrinsic_status(status: TransactionStatus<String>) -> ExtrinsicStatus {
	match status {
		TransactionStatus::InBlock(hash) | TransactionStatus::Finalized(hash) => {
			ExtrinsicStatus::Included(hash)
		},
		TransactionStatus::Future | TransactionStatus::Ready | TransactionStatus::Broadcast(_) => {
			ExtrinsicStatus::Pending
		},
		TransactionStatus::Invalid => ExtrinsicStatus::Rejected("invalid"),
		TransactionStatus::Dropped => ExtrinsicStatus::Rejected("dropped"),
		TransactionStatus::Usurped(_) => ExtrinsicStatus::Rejected("usurped"),
		TransactionStatus::Retracted(_) => ExtrinsicStatus::Rejected("retracted"),
		TransactionStatus::FinalityTimeout(_) => ExtrinsicStatus::Rejected("finalityTimeout"),
	}
}

fn value_to_params(value: Value) -> Result<RpcParams, StatementAllowanceError> {
	let Value::Array(values) = value else {
		return Err(RpcError::ParamsNotArray.into());
	};
	let mut params = RpcParams::new();
	for value in values {
		params.push(value).map_err(RpcError::ParamEncode)?;
	}
	Ok(params)
}

fn decode_hex(value: &str) -> Result<Vec<u8>, StatementAllowanceError> {
	hex::decode(value.strip_prefix("0x").unwrap_or(value))
		.map_err(|err| RpcError::StorageHex(err).into())
}

#[cfg(test)]
pub mod testing;

#[cfg(test)]
mod tests;
