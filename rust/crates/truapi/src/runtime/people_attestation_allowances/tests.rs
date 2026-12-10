use super::*;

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
