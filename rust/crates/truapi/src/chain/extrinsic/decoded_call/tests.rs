use serde_json::json;
use subxt::{
	ArcMetadata,
	ext::scale_value::{self, Value},
};

use super::{
	CallDecodeError, CallJsonWriter, DecodedCall, ss58_address, ss58_prefix, ss58_prefix_bytes,
};
use crate::test_support::asset_hub_fixture_metadata;

/// Alice's sr25519 public key, whose addresses Substrate documents.
const ALICE: [u8; 32] = [
	0xd4, 0x35, 0x93, 0xc7, 0x15, 0xfd, 0xd3, 0x1c, 0x61, 0x14, 0x1a, 0xbd, 0x04, 0xa9, 0x9f, 0xd6,
	0x82, 0x2c, 0x85, 0x58, 0x85, 0x4c, 0xcd, 0xe3, 0x9a, 0x56, 0x84, 0xe7, 0xa5, 0x6d, 0xa2, 0x7d,
];

/// Alice's address with the Polkadot prefix, 0, which the Asset Hub fixture declares.
const ALICE_POLKADOT: &str = "15oF4uVJwmo4TdGW7VfQxNLavjCXviqxT9S1MgbjMNHr6Sp5";

/// `call` encoded as the chain's outer `Call` enum.
fn encode_call(metadata: &ArcMetadata, call: &Value) -> Vec<u8> {
	let mut call_data = Vec::new();
	let call_type = metadata.outer_enums().call_enum_ty();
	scale_value::scale::encode_as_type(call, call_type, metadata.types(), &mut call_data)
		.expect("the call fits the chain's Call enum");
	call_data
}

fn transfer_to_alice(amount: u128) -> Value {
	let dest = Value::unnamed_variant("Id", [Value::from_bytes(ALICE)]);
	let transfer = Value::named_variant(
		"transfer_keep_alive",
		[("dest", dest), ("value", Value::u128(amount))],
	);
	Value::unnamed_variant("Balances", [transfer])
}

fn remark(bytes: &[u8]) -> Value {
	let remark = Value::named_variant("remark", [("remark", Value::from_bytes(bytes))]);
	Value::unnamed_variant("System", [remark])
}

fn call_json(metadata: &ArcMetadata, call: &Value) -> serde_json::Value {
	let call_data = encode_call(metadata, call);
	DecodedCall::decode(metadata, &call_data).expect("the call decodes").to_json()
}

/// The prompt's title names the call by its pallet and function.
#[test]
fn a_decoded_call_names_its_pallet_and_function() {
	let metadata = asset_hub_fixture_metadata();
	let call_data = encode_call(&metadata, &transfer_to_alice(1));

	let call = DecodedCall::decode(&metadata, &call_data).expect("a transfer decodes");

	assert_eq!(call.module_name(), "Balances");
	assert_eq!(call.function_name(), "transfer_keep_alive");
}

/// The user approves what the JSON shows, so the destination must read as the
/// address the chain's own tools show for it.
#[test]
fn a_transfer_shows_its_destination_in_the_chains_address_format() {
	let metadata = asset_hub_fixture_metadata();

	let json = call_json(&metadata, &transfer_to_alice(1_000_000_000_000));

	let expected = json!({
		"Balances": {
			"transfer_keep_alive": { "dest": { "Id": ALICE_POLKADOT }, "value": 1_000_000_000_000u64 }
		}
	});
	assert_eq!(json, expected);
}

/// The user reads bytes they approve as the hex the chain's tools show.
#[test]
fn bytes_show_as_hex() {
	let metadata = asset_hub_fixture_metadata();

	let json = call_json(&metadata, &remark(b"hello"));

	assert_eq!(json, json!({ "System": { "remark": { "remark": "0x68656c6c6f" } } }));
}

/// A list with one element is still a list. Unwrapping it would show a batch
/// of one call as the call itself.
#[test]
fn a_batch_of_one_call_shows_as_a_list() {
	let metadata = asset_hub_fixture_metadata();
	let calls = Value::unnamed_composite([remark(b"hello")]);
	let batch = Value::named_variant("batch_all", [("calls", calls)]);

	let json = call_json(&metadata, &Value::unnamed_variant("Utility", [batch]));

	let expected = json!({
		"Utility": { "batch_all": { "calls": [{ "System": { "remark": { "remark": "0x68656c6c6f" } } }] } }
	});
	assert_eq!(json, expected);
}

/// A JSON number above 64 bits loses precision in most parsers.
#[test]
fn an_amount_wider_than_64_bits_shows_as_a_decimal_string() {
	let metadata = asset_hub_fixture_metadata();

	let json = call_json(&metadata, &transfer_to_alice(u128::MAX));

	let value = &json["Balances"]["transfer_keep_alive"]["value"];
	assert_eq!(value, &json!("340282366920938463463374607431768211455"));
}

/// A variant without fields reads as its name, as `None` does in Rust.
#[test]
fn a_variant_without_fields_shows_as_its_name() {
	let metadata = asset_hub_fixture_metadata();
	let writer = CallJsonWriter { types: metadata.types(), ss58_prefix: 0 };
	let none = Value::unnamed_variant("None", []).map_context(|()| u32::MAX);

	assert_eq!(writer.write(&none), json!("None"));
}

/// The core confirms and later signs exactly these bytes, so bytes after the
/// call must not ride along unseen.
#[test]
fn bytes_after_the_call_are_refused() {
	let metadata = asset_hub_fixture_metadata();
	let mut call_data = encode_call(&metadata, &remark(b"hello"));
	call_data.push(0);

	let error = DecodedCall::decode(&metadata, &call_data).expect_err("a trailing byte is refused");

	assert!(matches!(error, CallDecodeError::LeftoverBytes(1)), "got {error:?}");
}

/// A call cut short is not a call the user can review.
#[test]
fn a_truncated_call_is_refused() {
	let metadata = asset_hub_fixture_metadata();
	let call_data = encode_call(&metadata, &remark(b"hello"));

	let error = DecodedCall::decode(&metadata, &call_data[..call_data.len() - 1])
		.expect_err("a truncated call is refused");

	assert!(matches!(error, CallDecodeError::Malformed(_)), "got {error:?}");
}

/// Bytes the chain has no call for are not a call the user can review.
#[test]
fn a_call_of_an_unknown_pallet_is_refused() {
	let metadata = asset_hub_fixture_metadata();

	let error = DecodedCall::decode(&metadata, &[0xff, 0x00]).expect_err("pallet 255 is unknown");

	assert!(matches!(error, CallDecodeError::Malformed(_)), "got {error:?}");
}

/// The fixture's chain shows Polkadot addresses, which the transfer test relies on.
#[test]
fn the_asset_hub_fixture_names_the_polkadot_address_prefix() {
	assert_eq!(ss58_prefix(&asset_hub_fixture_metadata()), 0);
}

/// Each prefix must give the address the chain's own tools show.
#[test]
fn an_address_matches_substrates_for_one_byte_prefixes() {
	let addresses = [0, 2, 42].map(|prefix| ss58_address(ALICE, prefix));

	assert_eq!(
		addresses,
		[
			ALICE_POLKADOT,
			"HNZata7iMYWmk5RvZRTiAsSDhV8366zq2YGb3tLH5Upf74F",
			"5GrwvaEF5zXb26Fz9rcQpDWS57CtERHpNehXCPcNoHGKutQY",
		]
	);
}

/// Prefixes from 64 take two bytes, laid out as Substrate's `to_ss58check_with_version`.
#[test]
fn a_prefix_from_64_takes_two_bytes() {
	assert_eq!(ss58_prefix_bytes(1284), vec![0x41, 0x05]);
}

/// Substrate keeps a prefix's low 14 bits, so a prefix that masks below 64
/// takes one byte.
#[test]
fn a_prefix_keeps_its_low_14_bits() {
	assert_eq!(ss58_prefix_bytes(1 << 14), vec![0x00]);
}
