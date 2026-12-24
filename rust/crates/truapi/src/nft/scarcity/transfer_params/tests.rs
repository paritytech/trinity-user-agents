use super::InstanceRevision;
use crate::nft::revoke_hint::RevokeDetectionHint;

const REVISION: InstanceRevision = InstanceRevision { instance: 42, state_nonce: 7 };

/// A value with bytes left over is not a revision this host wrote.
#[test]
fn a_hint_with_trailing_bytes_carries_no_revision() {
	let mut bytes = RevokeDetectionHint::from(REVISION).value.into_inner();
	bytes.push(0);
	let value = bytes.try_into().expect("17 bytes fit");
	let hint = RevokeDetectionHint { tag: *b"scarcity", value };

	assert!(InstanceRevision::try_from(&hint).is_err());
}
