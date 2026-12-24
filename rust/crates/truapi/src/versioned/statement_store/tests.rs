use super::*;
use parity_scale_codec::Encode;

// The verdict's discriminants are part of the wire contract.
#[test]
fn a_version_2_submit_reply_says_how_far_the_statement_got() {
	let replies = [
		v02::RemoteStatementStoreSubmitResponse::Stored,
		v02::RemoteStatementStoreSubmitResponse::Broadcast,
	]
	.map(|verdict| hex::encode(RemoteStatementStoreSubmitResponse::V2(verdict).encode()));

	assert_eq!(replies, ["0100".to_string(), "0101".to_string()]);
}

#[test]
fn a_version_1_caller_gets_an_empty_success_for_either_verdict() {
	for verdict in [
		v02::RemoteStatementStoreSubmitResponse::Stored,
		v02::RemoteStatementStoreSubmitResponse::Broadcast,
	] {
		let reply = RemoteStatementStoreSubmitResponse::from_latest(verdict, 1);

		assert_eq!(hex::encode(reply.encode()), "00");
	}
}

// A product that sends version 2 submits the same statement as version 1, so
// the deployed version 1 shape decodes under the new tag.
#[test]
fn a_version_2_submit_error_keeps_the_version_1_payload() {
	let reason = v01::GenericError { reason: "no".to_string() };
	let v1 = RemoteStatementStoreSubmitError::V1(reason.clone()).encode();
	let v2 = RemoteStatementStoreSubmitError::V2(reason).encode();

	assert_eq!((v1[0], v2[0], &v1[1..]), (0, 1, &v2[1..]));
}
