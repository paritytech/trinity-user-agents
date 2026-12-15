use super::InstanceRevision;
use crate::nft::revoke_hint::{HintValue, RevokeDetectionHint};

const REVISION: InstanceRevision = InstanceRevision { instance: 42, state_nonce: 7 };

/// The recipient reads back exactly the revision the sender recorded at
/// handoff, which its deposit then compares where the instance stands with.
#[test]
fn a_hint_carries_the_revision_to_the_recipient() {
	let hint = RevokeDetectionHint::from(REVISION);

	assert_eq!(InstanceRevision::from_revoke_detection_hint(&hint), Some(REVISION));
}

/// A hint in another NFT format says nothing about a Scarcity instance, even
/// when its value happens to decode as one.
#[test]
fn a_hint_in_another_format_carries_no_revision() {
	let scarcity = RevokeDetectionHint::from(REVISION);
	let other = RevokeDetectionHint { tag: *b"othernft", value: scarcity.value };

	assert_eq!(InstanceRevision::from_revoke_detection_hint(&other), None);
}

/// A value with bytes left over is not a revision this host wrote.
#[test]
fn a_hint_with_trailing_bytes_carries_no_revision() {
	let mut bytes = RevokeDetectionHint::from(REVISION).value.as_bytes().to_vec();
	bytes.push(0);
	let value = HintValue::try_new(bytes).expect("17 bytes fit");
	let hint = RevokeDetectionHint { tag: *b"scarcity", value };

	assert_eq!(InstanceRevision::from_revoke_detection_hint(&hint), None);
}
