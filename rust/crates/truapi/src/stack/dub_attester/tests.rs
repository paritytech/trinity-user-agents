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
