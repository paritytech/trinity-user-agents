use futures::executor::block_on;
use subxt::{
	Metadata,
	dynamic::{Value, tx},
	ext::{frame_decode::extrinsics::decode_extrinsic, scale_value},
	tx::Payload,
	utils::{AccountId32, H256},
};

use crate::{
	chain::extrinsic::{
		DecodedCall, ExtrinsicBuilder,
		tests::{ASSET_HUB, GENESIS, offline_source::OfflineSource, runtime, test_signer},
	},
	test_support::asset_hub_fixture_metadata,
};

fn asset_hub() -> OfflineSource {
	OfflineSource::new(H256(GENESIS), runtime(ASSET_HUB))
}

const AMOUNT: u128 = 1_000_000_000_000;

fn destination() -> Value {
	Value::unnamed_variant("Id", [Value::from_bytes(AccountId32([7; 32]).0)])
}

fn transfer() -> impl Payload + Send {
	tx("Balances", "transfer_keep_alive", vec![destination(), Value::u128(AMOUNT)])
}

/// The transfer as one value of the runtime's Call enum, encoded.
fn encoded_transfer(metadata: &Metadata) -> Vec<u8> {
	let args = [("dest", destination()), ("value", Value::u128(AMOUNT))];
	let call = Value::unnamed_variant(
		"Balances",
		[Value::named_variant("transfer_keep_alive", args)],
	);
	let mut call_data = Vec::new();
	let call_type = metadata.outer_enums().call_enum_ty();
	scale_value::scale::encode_as_type(&call, call_type, metadata.types(), &mut call_data)
		.expect("the transfer fits the runtime's Call enum");
	call_data
}

/// The call bytes of the extrinsic `builder` signs.
fn signed_call_bytes(builder: ExtrinsicBuilder<'_>) -> Vec<u8> {
	let signer = test_signer();
	let built = block_on(builder.with_origin(&signer).build()).expect("the transfer builds");
	let metadata = Metadata::decode_from(ASSET_HUB).expect("the fixture decodes");
	let bytes = built.extrinsic.bytes();
	let decoded =
		decode_extrinsic(&mut &bytes[..], &metadata, metadata.types()).expect("it decodes");
	bytes[decoded.call_data_range()].to_vec()
}

/// A product's call must reach the chain exactly as the product encoded it.
#[test]
fn a_decoded_call_signs_the_same_call_as_its_payload() {
	let metadata = asset_hub_fixture_metadata();
	let call_data = encoded_transfer(&metadata);
	let source = asset_hub();

	let from_payload = signed_call_bytes(source.start_build().with_call(transfer()));
	let decoded = DecodedCall::decode(&metadata, &call_data).expect("the transfer decodes");
	let from_bytes = signed_call_bytes(source.start_build().with_decoded_call(decoded));

	assert_eq!(from_bytes, from_payload);
}
