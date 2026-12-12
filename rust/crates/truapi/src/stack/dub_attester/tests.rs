use super::*;

/// The descriptors name the DUB by its base URL with a trailing slash, as the
/// apps' own clients take it, and the endpoint sits under it.
#[test]
fn the_endpoint_is_under_the_dubs_base_url() {
	let urls = ["https://identity.parity-prod.parity.io/", "https://dub.test/base/", "not a url"]
		.map(attester_url);

	assert_eq!(
		urls,
		[
			Some("https://identity.parity-prod.parity.io/api/v1/attester".to_string()),
			Some("https://dub.test/base/api/v1/attester".to_string()),
			None,
		]
	);
}

/// What Paseo's DUB answers, and answers that name no account. Reading
/// anything else as an account would check the wrong one on People.
#[test]
fn only_a_32_byte_account_in_hex_is_an_attester() {
	let account = "b6b08cb3c4503b9dfaa2847b454400046cb591a3f502172ecb6374674faa5403";
	let answers = [
		format!(r#"{{"attester":"0x{account}"}}"#),
		format!(r#"{{"attester":"{account}"}}"#),
		format!(r#"{{"attester":"0x{}"}}"#, &account[2..]),
		r#"{"attester":"0xzz"}"#.to_string(),
		r#"{"verifier":"0x00"}"#.to_string(),
		"<html>".to_string(),
	];

	let read = answers.map(|answer| attester_in(answer.as_bytes()));

	let expected: [u8; 32] = hex::decode(account)
		.expect("the account is hex")
		.try_into()
		.expect("the account is 32 bytes");
	assert_eq!(read, [Some(expected), Some(expected), None, None, None, None]);
}

/// The key Paseo Next's People chain stores the allowance of its DUB's
/// attester under, as `state_getKeysPaged` lists it. A key built any other
/// way reads an empty entry, and every DUB would look unattested.
#[test]
fn the_key_is_the_one_people_stores_the_allowance_under() {
	let attester: [u8; 32] =
		hex::decode("b6b08cb3c4503b9dfaa2847b454400046cb591a3f502172ecb6374674faa5403")
			.expect("the attester is hex")
			.try_into()
			.expect("the attester is 32 bytes");

	assert_eq!(
		hex::encode(attestation_allowance_key(&attester)),
		"276fc15f94f88f19ef554a8ff43748556c50aa85bc16da3a9911e2939926dd7e\
		 d113ee68ed20f91e09b20cb29d478327\
		 b6b08cb3c4503b9dfaa2847b454400046cb591a3f502172ecb6374674faa5403"
	);
}

/// The key every chain keeps block 0's hash under, as Paseo Next's People
/// chain answers it with its genesis hash. A key built any other way reads
/// nothing, and People would never count as the stack's.
#[test]
fn the_genesis_key_is_the_one_a_chain_keeps_block_zeros_hash_under() {
	assert_eq!(
		hex::encode(block_zero_hash_key()),
		"26aa394eea5630e07c48ae0c9558cef7a44704b568d21667356a5a050c118746b4def25cfda6ef3a00000000"
	);
}
