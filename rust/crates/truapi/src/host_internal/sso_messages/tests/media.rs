//! SCALE fixtures for the existing #1217 / #1258 paired-wallet wire.

use super::*;

const PRODUCT_HEX: &str = "246d796170702e646f74"; // compact length, then "myapp.dot"

fn assert_request<R: SsoRequest>(request: R, expected: &str) {
	assert_wire(RemoteMessage::request("q".into(), request), expected);
}

fn assert_response<R: SsoRequest>(payload: R::Response, expected: &str) {
	assert_wire(
		RemoteMessage {
			message_id: "r".into(),
			data: RemoteMessageData::V1(R::response_into_message(Response {
				responding_to: "q".into(),
				payload,
			})),
		},
		expected,
	);
}

fn assert_wire(message: RemoteMessage, expected: &str) {
	assert_eq!(hex::encode(message.encode()), expected);
	assert_eq!(decode_remote_message(&hex::decode(expected).unwrap()).unwrap(), message);
}

#[test]
fn media_endpoint_certification_matches_the_deployed_request_and_response() {
	assert_request(
		MediaEndpointCertificationRequest {
			product_id: "myapp.dot".into(),
			unsigned_advertisement: vec![0xde, 0xad],
		},
		&format!("0471001e{PRODUCT_HEX}08dead"),
	);
	assert_response::<MediaEndpointCertificationRequest>(
		Ok([0xab; 64]),
		&format!("0472001f047100{}", "ab".repeat(64)),
	);
	use MediaEndpointCertificationError::*;
	for (error, wire) in [
		(Disconnected, "0472001f04710100"),
		(Rejected, "0472001f04710101"),
		(Unavailable, "0472001f04710102"),
	] {
		assert_response::<MediaEndpointCertificationRequest>(Err(error), wire);
	}
}

#[test]
fn media_product_subtree_resolution_reuses_the_deployed_request_and_response() {
	assert_request(
		ProductSubtreeRequest { product_id: ProductId::for_test("myapp.dot") },
		&format!("04710010{PRODUCT_HEX}"),
	);
	assert_response::<ProductSubtreeRequest>(
		Ok([0xcd; 32]),
		&format!("04720011047100{}", "cd".repeat(32)),
	);
	assert_response::<ProductSubtreeRequest>(Err("no".into()), "04720011047101086e6f");
}

#[test]
fn media_certification_rejects_oversized_empty_and_truncated_fields() {
	for (product_id, unsigned_advertisement) in [
		("a".repeat(MAX_PRODUCT_ID_BYTES + 1), vec![1]),
		("myapp.dot".into(), vec![0; MAX_UNSIGNED_ADVERTISEMENT_BYTES + 1]),
		(String::new(), vec![1]),
		("myapp.dot".into(), Vec::new()),
	] {
		let request = MediaEndpointCertificationRequest { product_id, unsigned_advertisement };
		let wire = RemoteMessage::request("q".into(), request).encode();
		assert!(decode_remote_message(&wire).is_err());
	}
	let truncated = hex::decode(format!("0471001e{PRODUCT_HEX}08de")).unwrap();
	assert!(decode_remote_message(&truncated).is_err());
}
