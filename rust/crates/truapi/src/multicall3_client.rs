//! Several contract calls in one request, through the Multicall3 contract.

use alloy_sol_types::SolCall;
use thiserror::Error;

use crate::evm_contract::{EvmContractError, describe_revert};

alloy_sol_types::sol! {
	struct Call3 {
		address target;
		bool allowFailure;
		bytes callData;
	}

	// `Result` in the contract, which would shadow the standard `Result` here.
	struct CallResult {
		bool success;
		bytes returnData;
	}

	function aggregate3(Call3[] calldata calls) external payable returns (CallResult[] memory);
}

/// One call of a multicall request.
pub struct ContractCall {
	/// The contract that the call goes to.
	pub contract: [u8; 20],
	/// The ABI-encoded input of the call.
	pub input: Vec<u8>,
	/// Whether the multicall request continues when this call fails.
	pub allow_failure: bool,
}

/// Why a multicall request failed as a whole.
#[derive(Debug, Error)]
#[must_use]
pub enum MulticallError {
	/// No contract is at the Multicall3 address.
	#[error("no contract is at the Multicall3 address")]
	ContractNotPresent,
	/// The call to the Multicall3 contract failed.
	#[error("the call to the Multicall3 contract failed")]
	CallError(#[source] EvmContractError),
	/// The return data of the Multicall3 contract did not decode.
	#[error("the return data of the Multicall3 contract did not decode")]
	DecodeError(#[source] alloy_sol_types::Error),
}

/// The core's interface to the Multicall3 contract at one address.
pub struct Multicall3Client {
	address: [u8; 20],
}

impl Multicall3Client {
	/// Creates a client of the Multicall3 contract at `address`.
	pub fn new(address: [u8; 20]) -> Self {
		Self { address }
	}

	/// Runs `calls` in one multicall request and returns one result per call,
	/// in call order.
	///
	/// The method sends its request with `read`, which makes one contract
	/// read. A call that fails with return data is
	/// [`EvmContractError::Reverted`], and a call that fails without return
	/// data is [`EvmContractError::FailedWithoutReturnData`].
	pub async fn aggregate3(
		&self,
		read: impl AsyncFnOnce(&[u8; 20], Vec<u8>) -> Result<Vec<u8>, EvmContractError>,
		calls: Vec<ContractCall>,
	) -> Result<Vec<Result<Vec<u8>, EvmContractError>>, MulticallError> {
		let calls: Vec<Call3> = calls
			.into_iter()
			.map(|ContractCall { contract, input, allow_failure }| Call3 {
				target: contract.into(),
				allowFailure: allow_failure,
				callData: input.into(),
			})
			.collect();
		let call_count = calls.len();
		let input = aggregate3Call { calls }.abi_encode();
		let output = read(&self.address, input).await.map_err(MulticallError::CallError)?;
		if !is_contract_present(&output) {
			return Err(MulticallError::ContractNotPresent);
		}
		let results = aggregate3Call::abi_decode_returns_validate(&output)
			.map_err(MulticallError::DecodeError)?;
		if results.len() != call_count {
			return Err(MulticallError::DecodeError(alloy_sol_types::Error::custom(format!(
				"{} results for {call_count} calls",
				results.len()
			))));
		}
		Ok(results.into_iter().map(call_result).collect())
	}
}

/// Stands in for the check of whether `output` came from a contract at the
/// Multicall3 address: the core assumes that one is there.
fn is_contract_present(_output: &[u8]) -> bool {
	true
}

fn call_result(
	CallResult { success, returnData }: CallResult,
) -> Result<Vec<u8>, EvmContractError> {
	if success {
		return Ok(returnData.into());
	}
	if returnData.is_empty() {
		return Err(EvmContractError::FailedWithoutReturnData);
	}
	Err(EvmContractError::Reverted { detail: describe_revert(&returnData) })
}

#[cfg(test)]
mod tests;
