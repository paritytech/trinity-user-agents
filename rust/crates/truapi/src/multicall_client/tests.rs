use alloy_primitives::Bytes;
use alloy_sol_types::{Revert, SolError};
use futures::executor::block_on;

use super::*;

use crate::test_support::MULTICALL_ADDRESS;

impl From<Call3> for AggregatedCall {
	fn from(Call3 { target, allowFailure, callData }: Call3) -> Self {
		let on_failure = if allowFailure { OnFailure::Continue } else { OnFailure::FailRequest };
		Self::new(target.into_array(), callData.into(), on_failure)
	}
}

/// The calls of the tests, written by hand, so that the expected request does
/// not come from `AggregatedCall::new`.
fn test_calls() -> Vec<Call3> {
	vec![
		Call3 { target: [0x22; 20].into(), allowFailure: true, callData: vec![0xa1, 0xa1].into() },
		Call3 { target: [0x33; 20].into(), allowFailure: false, callData: vec![0xb2].into() },
		Call3 { target: [0x44; 20].into(), allowFailure: true, callData: Bytes::new() },
	]
}

#[test]
fn a_multicall_request_goes_to_the_client_address_with_the_calls_in_order() {
	let mut run_call_arguments = None;
	let _ = block_on(MulticallClient::new(MULTICALL_ADDRESS).aggregate3(
		async |address: &[u8; 20], request: Vec<u8>| {
			run_call_arguments = Some((*address, request));
			Err(EvmContractError::FailedWithoutReturnData)
		},
		test_calls().into_iter().map(AggregatedCall::from).collect(),
	));

	let (address, request) = run_call_arguments.expect("the client calls `run_call`");
	let calls_in_request = aggregate3Call::abi_decode(&request)
		.expect("the request is an `aggregate3` call")
		.calls;

	assert_eq!((address, calls_in_request), (MULTICALL_ADDRESS, test_calls()));
}

#[test]
fn each_call_gets_its_result_in_call_order() {
	let answer = aggregate3Call::abi_encode_returns(&vec![
		CallResult { success: true, returnData: Bytes::from_static(&[1]) },
		CallResult { success: false, returnData: Revert::from("no such name").abi_encode().into() },
		CallResult { success: false, returnData: Bytes::new() },
	]);

	// `EvmContractError` has no `PartialEq`, so each failure is compared as its message.
	let outcomes: Vec<Result<Vec<u8>, String>> =
		block_on(MulticallClient::new(MULTICALL_ADDRESS).aggregate3(
			async |_: &[u8; 20], _: Vec<u8>| Ok(answer),
			test_calls().into_iter().map(AggregatedCall::from).collect(),
		))
		.expect("the answer holds one result per call")
		.into_iter()
		.map(|result| result.map_err(|error| error.to_string()))
		.collect();

	assert_eq!(
		outcomes,
		vec![
			Ok(vec![1]),
			Err("contract reverted: revert: no such name".to_string()),
			Err("the call failed and returned no data".to_string()),
		]
	);
}

#[test]
fn a_request_without_one_result_per_call_fails_as_a_whole() {
	let aggregate3_with = |run_call_result: Result<Vec<u8>, EvmContractError>| {
		let run_call = async |_: &[u8; 20], _: Vec<u8>| run_call_result;
		block_on(
			MulticallClient::new(MULTICALL_ADDRESS)
				.aggregate3(run_call, test_calls().into_iter().map(AggregatedCall::from).collect()),
		)
	};
	let answer_with_one_result = aggregate3Call::abi_encode_returns(&vec![CallResult {
		success: true,
		returnData: Bytes::new(),
	}]);
	let dispatch_error = EvmContractError::Dispatch { detail: "0x00".to_string() };

	std::assert_matches!(aggregate3_with(Err(dispatch_error)), Err(MulticallError::CallError(_)));
	std::assert_matches!(aggregate3_with(Ok(vec![0xff])), Err(MulticallError::DecodeError { .. }));
	std::assert_matches!(
		aggregate3_with(Ok(answer_with_one_result)),
		Err(MulticallError::DecodeError { .. })
	);
}
