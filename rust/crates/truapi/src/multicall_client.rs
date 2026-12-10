//! Several contract calls in one request, through the Multicall3 contract.

use alloy_sol_types::SolCall;
use thiserror::Error;

use crate::evm_contract::{EvmContractError, describe_revert};

alloy_sol_types::sol! {
	#[cfg_attr(test, derive(Debug, PartialEq))]
	struct Call3 {
		address target;
		bool allowFailure;
		bytes callData;
	}

	struct CallResult {
		bool success;
		bytes returnData;
	}

	function aggregate3(Call3[] calldata calls) external payable returns (CallResult[] memory);
}

/// One call of a multicall request.
pub struct AggregatedCall(Call3);

/// How a multicall request handles a call that fails.
pub enum OnFailure {
	/// The multicall request continues when the call fails.
	Continue,
	/// The whole multicall request fails when the call fails.
	FailRequest,
}

impl AggregatedCall {
	/// Creates a call to `contract` with `input`, which must be ABI-encoded.
	pub fn new(contract: [u8; 20], input: Vec<u8>, on_failure: OnFailure) -> Self {
		let allow_failure = matches!(on_failure, OnFailure::Continue);
		Self(Call3 { target: contract.into(), allowFailure: allow_failure, callData: input.into() })
	}
}

impl From<AggregatedCall> for Call3 {
	fn from(call: AggregatedCall) -> Self {
		call.0
	}
}

/// Why a multicall request failed as a whole.
#[derive(Debug, Error)]
#[must_use]
pub enum MulticallError {
	/// The request to the Multicall3 contract failed, for example because a call
	/// with [`OnFailure::FailRequest`] failed and the Multicall3 contract reverted.
	#[error("the request to the Multicall3 contract failed")]
	CallError(#[source] EvmContractError),
	/// The Multicall3 contract returned data that the client could not decode.
	#[error("the return data of the Multicall3 contract did not decode: {detail}")]
	DecodeError {
		/// Decode failure reason.
		detail: String,
	},
}

/// Sends multicall requests to one Multicall3 contract.
pub struct MulticallClient {
	address: [u8; 20],
}

impl MulticallClient {
	/// Creates a client of the Multicall3 contract at `address`.
	pub fn new(address: [u8; 20]) -> Self {
		Self { address }
	}

	/// Runs `calls` in one multicall request and returns one result per call,
	/// in call order.
	///
	/// The method calls `run_call` once, with the Multicall3 address and the
	/// encoded request, and expects the contract's return data. It reports a
	/// failed call with return data as [`EvmContractError::Reverted`], and a
	/// failed call without return data as
	/// [`EvmContractError::FailedWithoutReturnData`], which can be a revert
	/// without data, a trap or an exhausted limit, because the client cannot
	/// distinguish them.
	///
	/// The whole request fails with [`MulticallError::CallError`] when `run_call`
	/// fails, and with [`MulticallError::DecodeError`] when the contract's return
	/// data does not decode into one result per call.
	pub async fn aggregate3(
		&self,
		run_call: impl AsyncFnOnce(&[u8; 20], Vec<u8>) -> Result<Vec<u8>, EvmContractError>,
		calls: Vec<AggregatedCall>,
	) -> Result<Vec<Result<Vec<u8>, EvmContractError>>, MulticallError> {
		let call_count = calls.len();
		let calls: Vec<Call3> = calls.into_iter().map(Call3::from).collect();
		let request = aggregate3Call { calls }.abi_encode();
		let output = run_call(&self.address, request).await.map_err(MulticallError::CallError)?;
		let results = aggregate3Call::abi_decode_returns_validate(&output)
			.map_err(|error| MulticallError::DecodeError { detail: error.to_string() })?;
		if results.len() != call_count {
			return Err(MulticallError::DecodeError {
				detail: format!("{} results for {call_count} calls", results.len()),
			});
		}
		Ok(results.into_iter().map(CallResult::into_result).collect())
	}
}

impl CallResult {
	fn into_result(self) -> Result<Vec<u8>, EvmContractError> {
		if self.success {
			return Ok(self.returnData.into());
		}
		if self.returnData.is_empty() {
			return Err(EvmContractError::FailedWithoutReturnData);
		}
		Err(EvmContractError::Reverted { detail: describe_revert(&self.returnData) })
	}
}

#[cfg(test)]
mod tests;
