use alloy_primitives::Bytes;
use futures::executor::block_on;

use super::*;

const MULTICALL_ADDRESS: [u8; 20] = [0x99; 20];

/// `aggregate3` with the calls of [`request_calls`], as `cast calldata` encodes
/// it.
const REQUEST: &str = concat!(
	"82ad56cb",
	"0000000000000000000000000000000000000000000000000000000000000020",
	"0000000000000000000000000000000000000000000000000000000000000003",
	"0000000000000000000000000000000000000000000000000000000000000060",
	"0000000000000000000000000000000000000000000000000000000000000100",
	"00000000000000000000000000000000000000000000000000000000000001a0",
	"0000000000000000000000002222222222222222222222222222222222222222",
	"0000000000000000000000000000000000000000000000000000000000000001",
	"0000000000000000000000000000000000000000000000000000000000000060",
	"0000000000000000000000000000000000000000000000000000000000000002",
	"a1a1000000000000000000000000000000000000000000000000000000000000",
	"0000000000000000000000003333333333333333333333333333333333333333",
	"0000000000000000000000000000000000000000000000000000000000000000",
	"0000000000000000000000000000000000000000000000000000000000000060",
	"0000000000000000000000000000000000000000000000000000000000000001",
	"b200000000000000000000000000000000000000000000000000000000000000",
	"0000000000000000000000004444444444444444444444444444444444444444",
	"0000000000000000000000000000000000000000000000000000000000000001",
	"0000000000000000000000000000000000000000000000000000000000000060",
	"0000000000000000000000000000000000000000000000000000000000000000",
);

/// An answer to [`REQUEST`], as `cast abi-encode` encodes it: the first call
/// returned `0x01`, the second reverted with `Error("no such name")`, and the
/// third failed without return data.
const ANSWER: &str = concat!(
	"0000000000000000000000000000000000000000000000000000000000000020",
	"0000000000000000000000000000000000000000000000000000000000000003",
	"0000000000000000000000000000000000000000000000000000000000000060",
	"00000000000000000000000000000000000000000000000000000000000000e0",
	"00000000000000000000000000000000000000000000000000000000000001c0",
	"0000000000000000000000000000000000000000000000000000000000000001",
	"0000000000000000000000000000000000000000000000000000000000000040",
	"0000000000000000000000000000000000000000000000000000000000000001",
	"0100000000000000000000000000000000000000000000000000000000000000",
	"0000000000000000000000000000000000000000000000000000000000000000",
	"0000000000000000000000000000000000000000000000000000000000000040",
	"0000000000000000000000000000000000000000000000000000000000000064",
	"08c379a000000000000000000000000000000000000000000000000000000000",
	"0000002000000000000000000000000000000000000000000000000000000000",
	"0000000c6e6f2073756368206e616d6500000000000000000000000000000000",
	"0000000000000000000000000000000000000000000000000000000000000000",
	"0000000000000000000000000000000000000000000000000000000000000000",
	"0000000000000000000000000000000000000000000000000000000000000040",
	"0000000000000000000000000000000000000000000000000000000000000000",
);

fn request_calls() -> Vec<ContractCall> {
	vec![
		ContractCall { contract: [0x22; 20], input: vec![0xa1, 0xa1], allow_failure: true },
		ContractCall { contract: [0x33; 20], input: vec![0xb2], allow_failure: false },
		ContractCall { contract: [0x44; 20], input: Vec::new(), allow_failure: true },
	]
}

/// The result of each call, with a failure as its message, because
/// `EvmContractError` has no `PartialEq`.
fn call_outcomes(results: Vec<Result<Vec<u8>, EvmContractError>>) -> Vec<Result<Vec<u8>, String>> {
	results
		.into_iter()
		.map(|result| result.map_err(|error| error.to_string()))
		.collect()
}

fn failure_kind(error: MulticallError) -> &'static str {
	match error {
		MulticallError::ContractNotPresent => "contract not present",
		MulticallError::CallError(_) => "call error",
		MulticallError::DecodeError(_) => "decode error",
	}
}

/// A test that builds the request and the answer with the client's own ABI
/// types passes with a wrong field order, so both come from another encoder.
#[test]
fn a_multicall_request_and_its_answer_match_the_contract_abi() {
	let mut reads = Vec::new();
	let results = block_on(MulticallClient::new(MULTICALL_ADDRESS).aggregate3(
		async |contract: &[u8; 20], input: Vec<u8>| {
			reads.push((*contract, hex::encode(input)));
			Ok(hex::decode(ANSWER).expect("the answer is hex"))
		},
		request_calls(),
	));

	assert_eq!(
		(reads, results.map(call_outcomes).map_err(failure_kind)),
		(
			vec![(MULTICALL_ADDRESS, REQUEST.to_string())],
			Ok(vec![
				Ok(vec![1]),
				Err("contract reverted: revert: no such name".to_string()),
				Err("the call failed and returned no data".to_string()),
			])
		)
	);
}

/// A caller reads `Err` as "no call has a result". A failed read, an answer
/// that is no list of results, and a list with another number of results than
/// calls each leave it without one result per call.
#[test]
fn a_request_without_one_result_per_call_fails_as_a_whole() {
	let one_result = aggregate3Call::abi_encode_returns(&vec![CallResult {
		success: true,
		returnData: Bytes::new(),
	}]);
	let failures = [
		Err(EvmContractError::Dispatch { detail: "0x00".to_string() }),
		Ok(vec![0xff]),
		Ok(one_result),
	]
	.map(|answer| {
		let read = async |_: &[u8; 20], _: Vec<u8>| answer;
		block_on(MulticallClient::new(MULTICALL_ADDRESS).aggregate3(read, request_calls()))
			.map(call_outcomes)
			.map_err(failure_kind)
	});

	assert_eq!(failures, [Err("call error"), Err("decode error"), Err("decode error")]);
}
