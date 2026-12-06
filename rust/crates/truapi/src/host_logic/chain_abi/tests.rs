use alloy_sol_types::{SolCall, sol};
use parity_scale_codec::{Compact, Decode, Encode};
use schnorrkel::{ExpansionMode, MiniSecretKey};

use super::*;
use crate::chain::{
	ChainPin, ContractResult, EvmContractError, ExecReturnValue, PinnedChainAbi, RawDispatchError,
	ReviveCall, StorageDeposit, TransactionPin, Weight,
};

const ASSET_HUB: &[u8] = include_bytes!(concat!(
	env!("CARGO_MANIFEST_DIR"),
	"/tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale"
));
const PIN: ChainPin = ChainPin {
	genesis: [0x22; 32],
	block: [0x33; 32],
	number: 123_456,
	spec_version: 3_004_000,
	transaction_version: 1,
};

sol! {
	function record(address who, bytes32 key, bytes data, bool active, uint256 limit);
}

#[test]
fn typed_abi_matches_solidity_binding_and_rejects_noncanonical_returns() {
	let input = recordCall {
		who: Address::repeat_byte(20),
		key: B256::repeat_byte(23),
		data: vec![0xfe, 0xff].into(),
		active: true,
		limit: U256::MAX,
	};
	let fields = vec![
		AbiValue::Address(input.who.into_array()),
		AbiValue::Bytes32(input.key.0),
		AbiValue::Bytes(input.data.to_vec()),
		AbiValue::Bool(true),
		AbiValue::Uint256(input.limit.to_string()),
	];
	assert_eq!(encode_call("record", fields.clone()).unwrap(), input.abi_encode());
	let types =
		[AbiType::Address, AbiType::Bytes32, AbiType::Bytes, AbiType::Bool, AbiType::Uint256];
	let encoded = input.abi_encode();
	assert_eq!(decode_returns(&types, &encoded[4..]).unwrap(), fields);
	let mut damaged = encoded[4..].to_vec();
	*damaged.last_mut().unwrap() = 1;
	assert!(decode_returns(&types, &damaged).is_err());
	let mut trailing = encoded[4..].to_vec();
	trailing.push(0);
	assert!(decode_returns(&types, &trailing).is_err());
}

#[test]
fn sr25519_import_requires_the_expected_public_key_and_retains_message_domain() {
	let key = MiniSecretKey::from_bytes(&[0x34; 32]).unwrap().expand(ExpansionMode::Ed25519);
	let public = key.to_public().to_bytes();
	let raw = b"explicit host fixture".to_vec();
	for (secret, encoding) in [
		(key.to_bytes(), SecretEncoding::Schnorrkel),
		(key.to_ed25519_bytes(), SecretEncoding::Ed25519Expanded),
	] {
		assert!(HostSr25519::new(&secret, encoding, [0; 32]).is_err());
		let host = HostSr25519::new(&secret, encoding, public).unwrap();
		let signature = host.sign(SigningMode::Watermarked, raw.clone()).unwrap();
		assert!(verify_sr25519(public, SigningMode::Watermarked, raw.clone(), signature).unwrap());
		assert!(!verify_sr25519(public, SigningMode::Substrate, raw.clone(), signature).unwrap());
	}
}

#[test]
fn revive_uses_metadata_for_a_storage_key_and_call_but_pins_rpc_to_one_block() {
	let context = PinnedChainAbi::new(PIN, ASSET_HUB).unwrap();
	let read = context.revive_original_account([0x40; 20]).unwrap();
	assert_eq!(read.method, "state_getStorage");
	assert_eq!(read.genesis, format!("0x{}", "22".repeat(32)));
	assert_eq!(read.params, ["0x735f040a5d490f1107ad9c56f5ca00d2c56ab6c1f203b345fe5879f8196277234040404040404040404040404040404040404040".to_string(), format!("0x{}", "33".repeat(32))]);
	assert_eq!(
		context
			.decode_storage::<[u8; 32]>("Revive", "OriginalAccount", &[0x42; 32])
			.unwrap(),
		[0x42; 32]
	);
	assert!(
		context
			.decode_storage::<[u8; 32]>("Revive", "OriginalAccount", &[0x42; 33])
			.is_err()
	);
	assert_eq!(context.revive_call_data(ReviveCall::MapAccount).unwrap(), [0x64, 7]);
}

#[test]
fn revive_simulation_distinguishes_revert_dispatch_and_trailing_bytes() {
	let context = PinnedChainAbi::new(PIN, ASSET_HUB).unwrap();
	let read = context.revive_simulation(&[0x11; 32], &[0x44; 20], &[7, 8, 9]).unwrap();
	assert_eq!(read.params[0], "ReviveApi_call");
	assert!(read.params[1].starts_with(&format!("0x{}{}", "11".repeat(32), "44".repeat(20))));
	assert!(read.params[1].ends_with("0c070809"));
	assert_eq!(read.params[2], read.block);
	let encode = |result| {
		ContractResult {
			_weight_consumed: Weight::default(),
			weight_required: Weight { ref_time: 30, proof_size: 40 },
			storage_deposit: StorageDeposit::Charge(5),
			max_storage_deposit: StorageDeposit::Charge(8),
			_gas_consumed: 0,
			result,
		}
		.encode()
	};
	let data = vec![7, 8, 9];
	let mut ok = encode(Ok(ExecReturnValue { flags: 0, data: data.clone() }));
	let output = context.decode_simulation(&ok).unwrap();
	assert_eq!((output.output, output.storage_deposit), (data.clone(), 8));
	ok.push(0);
	assert!(matches!(context.decode_simulation(&ok), Err(EvmContractError::Malformed(_))));
	let revert = encode(Ok(ExecReturnValue { flags: 1, data }));
	assert!(matches!(context.decode_simulation(&revert), Err(EvmContractError::Reverted { .. })));
	let dispatch = encode(Err(RawDispatchError(vec![0])));
	assert!(matches!(context.decode_simulation(&dispatch), Err(EvmContractError::Dispatch { .. })));
}

#[test]
fn portable_revive_signing_uses_the_pinned_mortal_version_and_rejects_unknown_pipeline() {
	let context = PinnedChainAbi::new(PIN, ASSET_HUB).unwrap();
	let key = MiniSecretKey::from_bytes(&[0x56; 32]).unwrap().expand(ExpansionMode::Ed25519);
	let signer =
		HostSr25519::new(&key.to_bytes(), SecretEncoding::Schnorrkel, key.to_public().to_bytes())
			.unwrap();
	let tx = TransactionPin { v5_pipeline: None, nonce: 19, period: 64, restrict_origins: None };
	let result = futures::executor::block_on(context.sign_revive_call(
		signer.signer(),
		tx,
		ReviveCall::MapAccount,
	))
	.unwrap();
	assert!(result.extrinsic.bytes().ends_with(&[0x64, 7]));
	assert_eq!(result.mortality.birth().hash.0, PIN.block);
	assert_eq!(result.mortality.death(), PIN.number + tx.period);
	let v5 = TransactionPin { v5_pipeline: Some(1), restrict_origins: Some(false), ..tx };
	let result = futures::executor::block_on(context.sign_revive_call(
		signer.signer(),
		v5,
		ReviveCall::MapAccount,
	))
	.unwrap();
	let mut framed = result.extrinsic.bytes();
	let _length = Compact::<u32>::decode(&mut framed).unwrap();
	assert_eq!(&framed[..2], &[0x45, 1]);
	assert!(framed.ends_with(&[0x64, 7]));
	let wrong = TransactionPin { v5_pipeline: Some(255), ..tx };
	assert!(
		futures::executor::block_on(context.sign_revive_call(
			signer.signer(),
			wrong,
			ReviveCall::MapAccount
		))
		.is_err()
	);
}
