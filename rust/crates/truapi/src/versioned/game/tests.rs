use super::*;
use parity_scale_codec::Encode;

// The domain error's discriminant is part of the wire contract.
#[test]
fn remind_errors_keep_their_discriminants() {
	let past = HostRemindNextGameError::V1(v01::HostRemindNextGameError::StartsInPast);

	assert_eq!(hex::encode(past.encode()), "0000");
}

// A version 2 reply tells the product which prompts the host consulted, and
// its permission discriminants are part of the wire contract.
#[test]
fn a_version_2_reminder_reply_lists_each_permission() {
	let reply = HostRemindNextGameResponse::V2(crate::v02::HostRemindNextGameResponse {
		alarm: crate::v02::GameReminderPermission::Granted,
		notifications: crate::v02::GameReminderPermission::Refused,
		calendar: crate::v02::GameReminderPermission::NotAsked,
	});
	let permissions = [
		crate::v02::GameReminderPermission::Granted,
		crate::v02::GameReminderPermission::Refused,
		crate::v02::GameReminderPermission::NotAsked,
	]
	.map(|permission| hex::encode(permission.encode()));

	assert_eq!(
		(hex::encode(reply.encode()), permissions),
		("01000102".to_string(), ["00".to_string(), "01".to_string(), "02".to_string()])
	);
}

// A product that sends version 2 asks with the same start time as version 1,
// so the deployed version 1 shape decodes under the new tag.
#[test]
fn a_version_2_reminder_request_and_error_keep_the_version_1_payload() {
	let request = HostRemindNextGameRequest::V2(v01::HostRemindNextGameRequest { starts_at: 1 });
	let past = HostRemindNextGameError::V2(v01::HostRemindNextGameError::StartsInPast);

	assert_eq!(
		(hex::encode(request.encode()), hex::encode(past.encode())),
		("010100000000000000".to_string(), "0100".to_string())
	);
}
