use frame_metadata::{RuntimeMetadata, RuntimeMetadataPrefixed};
use parity_scale_codec::{Decode, Encode};
use subxt::{
	ArcMetadata, Metadata,
	ext::scale_value::{self, Value},
};

use super::{
	CallDecodeError, CallTextFormatter, DecodedCall, ss58_address, ss58_prefix, ss58_prefix_bytes,
};
use crate::{
	chain::extrinsic::tests::ASSET_HUB, ss58::AddressPrefix,
	test_support::asset_hub_fixture_metadata,
};

/// Alice's sr25519 public key, whose addresses Substrate documents.
const ALICE: [u8; 32] = [
	0xd4, 0x35, 0x93, 0xc7, 0x15, 0xfd, 0xd3, 0x1c, 0x61, 0x14, 0x1a, 0xbd, 0x04, 0xa9, 0x9f, 0xd6,
	0x82, 0x2c, 0x85, 0x58, 0x85, 0x4c, 0xcd, 0xe3, 0x9a, 0x56, 0x84, 0xe7, 0xa5, 0x6d, 0xa2, 0x7d,
];

/// Alice's address with the Polkadot prefix, 0, which the Asset Hub fixture declares.
const ALICE_POLKADOT: &str = "15oF4uVJwmo4TdGW7VfQxNLavjCXviqxT9S1MgbjMNHr6Sp5";

fn prefix(value: u16) -> AddressPrefix {
	AddressPrefix::try_new(value).expect("SS58 holds the test's prefix")
}

/// Asset Hub's metadata, with `value` as the bytes of `System::SS58Prefix`, or
/// without that constant.
fn metadata_declaring(value: Option<Vec<u8>>) -> Metadata {
	let RuntimeMetadataPrefixed(magic, RuntimeMetadata::V16(mut metadata)) =
		RuntimeMetadataPrefixed::decode(&mut &ASSET_HUB[..]).expect("the fixture decodes")
	else {
		panic!("the Asset Hub fixture is V16");
	};
	let system = metadata.pallets.iter_mut().find(|pallet| pallet.name == "System");
	let constants = &mut system.expect("the fixture has System").constants;
	let index = constants.iter().position(|constant| constant.name == "SS58Prefix");
	let index = index.expect("the fixture declares its prefix");
	match value {
		Some(value) => constants[index].value = value,
		None => drop(constants.remove(index)),
	}
	Metadata::try_from(RuntimeMetadataPrefixed(magic, RuntimeMetadata::V16(metadata)))
		.expect("the edited fixture is valid metadata")
}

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

fn call_text(metadata: &ArcMetadata, call: &Value) -> String {
	let call_data = encode_call(metadata, call);
	DecodedCall::decode(metadata, &call_data).expect("the call decodes").to_text()
}

/// The prompt's title names the call by its pallet and call name.
#[test]
fn a_decoded_call_names_its_pallet_and_call() {
	let metadata = asset_hub_fixture_metadata();
	let call_data = encode_call(&metadata, &transfer_to_alice(1));

	let call = DecodedCall::decode(&metadata, &call_data).expect("a transfer decodes");

	assert_eq!(call.pallet_name(), "Balances");
	assert_eq!(call.call_name(), "transfer_keep_alive");
}

/// The user approves what the text shows, so the destination must read as the
/// address the chain's own tools show for it.
#[test]
fn a_transfer_shows_its_destination_in_the_chains_address_format() {
	let metadata = asset_hub_fixture_metadata();

	let text = call_text(&metadata, &transfer_to_alice(1_000_000_000_000));

	let expected = format!(
		"Balances (\n  transfer_keep_alive {{\n    dest: Id (\n      {ALICE_POLKADOT}\n    ),\n    value: 1000000000000\n  }}\n)"
	);
	assert_eq!(text, expected);
}

/// A remark is usually text, and the user reads it as the product wrote it.
#[test]
fn printable_bytes_show_as_quoted_text() {
	let metadata = asset_hub_fixture_metadata();

	let text = call_text(&metadata, &remark(b"hello"));

	assert_eq!(text, "System (\n  remark {\n    remark: \"hello\"\n  }\n)");
}

/// Bytes that are not printable text cannot be shown as text, so they show
/// as the hex the chain's tools show.
#[test]
fn other_bytes_show_as_hex() {
	let metadata = asset_hub_fixture_metadata();

	let text = call_text(&metadata, &remark(&[0xff, 0x00]));

	assert_eq!(text, "System (\n  remark {\n    remark: 0xff00\n  }\n)");
}

/// Control characters can hide or reorder what the user reads, so text that
/// holds one shows as hex.
#[test]
fn text_with_a_control_character_shows_as_hex() {
	let metadata = asset_hub_fixture_metadata();

	let text = call_text(&metadata, &remark(b"a\x07b"));

	assert_eq!(text, "System (\n  remark {\n    remark: 0x610762\n  }\n)");
}

/// Only a value whose type is a byte sequence shows as bytes. Small numbers
/// of another type, such as a `Vec<u32>`, stay numbers.
#[test]
fn small_numbers_of_another_type_are_left_to_scale_value() {
	let formatter = CallTextFormatter {
		metadata: asset_hub_fixture_metadata(),
		ss58_prefix: AddressPrefix::GENERIC,
	};
	let numbers =
		Value::unnamed_composite([Value::u128(1), Value::u128(2)]).map_context(|()| u32::MAX);

	let mut text = String::new();
	assert!(formatter.write(&numbers, &mut text).is_none(), "wrote {text}");
}

/// A number in text keeps every digit, so a 128-bit amount shows in full.
#[test]
fn an_amount_wider_than_64_bits_shows_in_full() {
	let metadata = asset_hub_fixture_metadata();

	let text = call_text(&metadata, &transfer_to_alice(u128::MAX));

	assert!(text.contains("value: 340282366920938463463374607431768211455"), "got {text}");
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
	assert_eq!(ss58_prefix(&asset_hub_fixture_metadata()), prefix(0));
}

/// The user reviews a call by the addresses in it, so a chain that declares no
/// prefix, or one no address can hold, still gets readable ones. They use the
/// generic prefix, since the low bits of a larger one can be another chain's.
#[test]
fn a_chain_without_a_valid_prefix_shows_the_generic_one() {
	let shown = [None, Some(vec![7]), Some(16384_u16.encode()), Some(16383_u16.encode())]
		.map(|value| ss58_prefix(&metadata_declaring(value)));

	assert_eq!(shown, [prefix(42), prefix(42), prefix(42), prefix(16383)]);
}

/// Each prefix must give the address the chain's own tools show.
#[test]
fn an_address_matches_substrates_for_one_byte_prefixes() {
	let addresses = [0, 2, 42].map(|value| ss58_address(ALICE, prefix(value)));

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
	assert_eq!(ss58_prefix_bytes(prefix(1284)), vec![0x41, 0x05]);
}
