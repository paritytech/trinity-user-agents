use bounded_collections::BoundedVec;
use parity_scale_codec::{Decode, Encode};

use super::RevokeDetectionHint;

/// A sender on another host may send any value, so the recipient refuses one
/// past the bound instead of keeping it.
#[test]
fn decoding_refuses_a_value_longer_than_64_bytes() {
	let longest = BoundedVec::try_from(vec![7; 64]).expect("64 bytes fit");
	let hint = RevokeDetectionHint { tag: *b"testtest", value: longest };
	let too_long = (*b"testtest", vec![7_u8; 65]).encode();

	assert_eq!(RevokeDetectionHint::decode(&mut hint.encode().as_slice()).ok(), Some(hint));
	assert!(RevokeDetectionHint::decode(&mut too_long.as_slice()).is_err());
}
