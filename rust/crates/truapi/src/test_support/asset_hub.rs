//! An Asset Hub node answering the `chainHead_v1` reads a dotNS lookup makes
//! through the follow hub: a follow with one best block, storage values and
//! `ReviveApi_call` views, each checked to be read at that block.

use parity_scale_codec::{Decode, Encode};
use serde_json::{Value, json};
use subxt::{
	config::substrate::{Digest, SubstrateHeader},
	utils::H256,
};

use crate::chain::{ContractResult, ExecReturnValue, StorageDeposit, Weight};

/// The best block every scripted read must name.
const BEST_BLOCK: [u8; 32] = [0x22; 32];

/// The `ReviveApi_call` output of a view that returns `data`, or reverts with
/// it when `reverted`.
pub fn view_output(data: Vec<u8>, reverted: bool) -> Vec<u8> {
	ContractResult {
		_weight_consumed: Weight::default(),
		weight_required: Weight::default(),
		storage_deposit: StorageDeposit::Charge(0),
		max_storage_deposit: StorageDeposit::Charge(0),
		_gas_consumed: 0,
		result: Ok(ExecReturnValue { flags: u32::from(reverted), data }),
	}
	.encode()
}

/// Answers one request of the follow a dotNS lookup reads through. `storage`
/// answers a storage key, and `view` answers a contract view with its whole
/// `ReviveApi_call` output (see [`view_output`]). Panics on any other method,
/// so a lookup that reached for a legacy read fails the test.
pub fn asset_hub_frames(
	request: &str,
	storage: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
	view: impl FnOnce(&[u8; 20], &[u8]) -> Vec<u8>,
) -> Vec<String> {
	let request: Value = serde_json::from_str(request).unwrap();
	let id = request.get("id").cloned().unwrap_or(Value::Null);
	let reply = |result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
	let head = hex_of(&BEST_BLOCK);
	let params = &request["params"];
	let event = |result: Value| {
		json!({
			"jsonrpc": "2.0",
			"method": "chainHead_v1_followEvent",
			"params": {"subscription": "asset-hub-follow", "result": result}
		})
		.to_string()
	};
	// The reply naming an operation, then the events that end it.
	let operation = |mut events: Vec<Value>| {
		let operation_id = format!("operation-{id}");
		let mut frames = vec![reply(json!({"result": "started", "operationId": operation_id}))];
		for event in &mut events {
			event["operationId"] = json!(operation_id);
		}
		frames.extend(events.into_iter().map(event));
		frames
	};
	match request["method"].as_str().unwrap() {
		"chainHead_v1_follow" => vec![
			reply(json!("asset-hub-follow")),
			event(json!({
				"event": "initialized",
				"finalizedBlockHashes": [head],
				"finalizedBlockRuntime": null
			})),
			event(json!({"event": "bestBlockChanged", "bestBlockHash": head})),
		],
		"chainHead_v1_header" => {
			let header = SubstrateHeader::<H256> {
				parent_hash: H256::zero(),
				number: 1,
				state_root: H256::zero(),
				extrinsics_root: H256::zero(),
				digest: Digest::default(),
			};
			vec![reply(json!(hex_of(&header.encode())))]
		},
		"chainHead_v1_storage" => {
			assert_eq!(params[1], json!(head), "a dotNS storage read left the best block");
			let key = &params[2][0]["key"];
			let items: Vec<Value> = storage(&bytes_of(key))
				.map(|value| json!({"key": key, "value": hex_of(&value)}))
				.into_iter()
				.collect();
			operation(vec![
				json!({"event": "operationStorageItems", "items": items}),
				json!({"event": "operationStorageDone"}),
			])
		},
		"chainHead_v1_call" => {
			assert_eq!(params[1], json!(head), "a dotNS view left the best block");
			assert_eq!(params[2], "ReviveApi_call");
			let args = bytes_of(&params[3]);
			// origin[32] ‖ dest[20] ‖ value u128 ‖ None ‖ None ‖ Vec(input).
			assert_eq!(&args[..32], &[0xee; 32], "views run as the always-mapped origin");
			assert_eq!(&args[52..70], &[0u8; 18], "zero value, no gas or deposit limit");
			let dest: [u8; 20] = args[32..52].try_into().unwrap();
			let input = Vec::<u8>::decode(&mut &args[70..]).unwrap();
			let output = hex_of(&view(&dest, &input));
			operation(vec![json!({"event": "operationCallDone", "output": output})])
		},
		"chainHead_v1_unpin" | "chainHead_v1_unfollow" | "chainHead_v1_stopOperation" => {
			vec![reply(Value::Null)]
		},
		method => panic!("a dotNS lookup sent {method}"),
	}
}

fn hex_of(bytes: &[u8]) -> String {
	format!("0x{}", hex::encode(bytes))
}

fn bytes_of(value: &Value) -> Vec<u8> {
	hex::decode(value.as_str().unwrap().trim_start_matches("0x")).unwrap()
}
