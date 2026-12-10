//! The chain capabilities implemented directly on `ChainRuntime`: the chain's
//! follow hub for heads, block data and validation, the legacy client for
//! nonces, storage watches and blocks the hub does not hold, and the shared
//! chainHead client for submission. One file per capability.

use core::error::Error;

use subxt::{backend::Backend, config::Header, utils::H256};
use subxt_rpcs::Error as RpcError;

use super::HashAndNumber;
use crate::chain_runtime::{ChainRuntime, HubError, LegacyConnection, RunError, RuntimeFailure};

mod account_nonces;
mod block_backend;
mod heads;
mod tx_submitter;
mod tx_validator;
mod watched_storage;

impl ChainRuntime {
	async fn legacy(&self, genesis: H256) -> Result<LegacyConnection, RuntimeFailure> {
		self.legacy_connection(genesis.as_bytes()).await
	}
}

/// A hub failure as `method` reports it. A chain the host refused keeps the
/// kind and reason of the host's own failure, a hub that ran out of time,
/// lost its follow or could not open one is unavailable for now, and anything
/// else is a failure of the node.
fn hub_failure(method: &'static str, error: HubError) -> RuntimeFailure {
	match error {
		HubError::Refused(failure) => failure.tagged(method),
		HubError::Deadline | HubError::Stopped | HubError::Unavailable(_) => {
			RuntimeFailure::unavailable_with_reason(method, error.to_string())
		},
		error => RuntimeFailure::host_failure(method, error.to_string()),
	}
}

/// The failure of a hub run whose operation fails only as the hub does.
fn run_failure(method: &'static str, error: RunError<HubError>) -> RuntimeFailure {
	hub_failure(method, run_error(error))
}

/// The hub's error from a run whose operation fails only as the hub does.
fn run_error(error: RunError<HubError>) -> HubError {
	match error {
		RunError::Hub(error) | RunError::Op(error) => error,
	}
}

/// Number of the block with `hash`, which the node must know.
async fn numbered(
	legacy: &LegacyConnection,
	hash: H256,
	method: &'static str,
) -> Result<HashAndNumber, RuntimeFailure> {
	let header = legacy
		.backend
		.block_header(hash)
		.await
		.map_err(|error| failure(method, error))?
		.ok_or_else(|| RuntimeFailure::host_failure(method, format!("unknown block {hash:?}")))?;
	Ok(HashAndNumber { hash, number: header.number() })
}

/// The latest finalized block.
async fn finalized_block(
	legacy: &LegacyConnection,
	method: &'static str,
) -> Result<HashAndNumber, RuntimeFailure> {
	let finalized = legacy
		.backend
		.latest_finalized_block_ref()
		.await
		.map_err(|error| failure(method, error))?
		.hash();
	numbered(legacy, finalized, method).await
}

/// A transport that failed or closed means the chain is unavailable for now;
/// anything else is a failure of the node or of decoding its answer.
fn failure(method: &'static str, error: impl Error + 'static) -> RuntimeFailure {
	let mut source: Option<&(dyn Error + 'static)> = Some(&error);
	while let Some(cause) = source {
		if let Some(RpcError::Client(_) | RpcError::DisconnectedWillReconnect(_)) =
			cause.downcast_ref()
		{
			return RuntimeFailure::unavailable_with_reason(method, error.to_string());
		}
		source = cause.source();
	}
	RuntimeFailure::host_failure(method, error.to_string())
}
