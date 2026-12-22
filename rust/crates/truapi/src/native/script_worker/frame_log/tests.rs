use parity_scale_codec::Encode;
use truapi::CallError;

use super::{Direction, FrameLine};
use crate::frame::{
	MESSAGE_TYPE_CANCEL, MESSAGE_TYPE_INTERRUPT, MESSAGE_TYPE_RECEIVE, MESSAGE_TYPE_REQUEST,
	MESSAGE_TYPE_RESPONSE, MESSAGE_TYPE_START, MESSAGE_TYPE_STOP, PROTOCOL_ERROR_KEY, Payload,
	ProtocolErrorV1, ProtocolMessage, VersionedProtocolError, request_ids, subscription_ids,
};

fn line_of(request_id: &str, method: (u8, u8), message_type: u8, value: Vec<u8>) -> String {
	let (trait_id, method_id) = method;
	let payload = Payload { trait_id, method_id, message_type, value };
	let frame = ProtocolMessage { request_id: request_id.to_string(), payload }.encode();
	FrameLine(&frame).to_string()
}

fn line(method: (u8, u8), message_type: u8, value: Vec<u8>) -> String {
	line_of("r1", method, message_type, value)
}

/// A person reading the log has to tell which call failed and how without the payload,
/// which can hold what the product keeps private.
#[test]
fn a_line_names_the_method_the_leg_and_the_outcome_without_the_payload() {
	let host_info = request_ids("system_host_info").expect("a request method");
	let host_info = (host_info.trait_id, host_info.method_id);
	let status = subscription_ids("account_connection_status_subscribe").expect("a subscription");
	let status = (status.trait_id, status.method_id);
	let failure = |error: CallError<()>| Err::<(), _>(error).encode();
	let mut own_error = failure(CallError::Domain(()));
	own_error.extend([7, 7, 7]);
	let unsupported = ProtocolErrorV1::UnsupportedMessage { trait_id: 9, method_id: 8 };
	let protocol_error = VersionedProtocolError::V1(unsupported).encode();

	let lines = [
		line(host_info, MESSAGE_TYPE_REQUEST, vec![1, 2, 3]),
		line(host_info, MESSAGE_TYPE_RESPONSE, vec![0, 9, 9]),
		line(host_info, MESSAGE_TYPE_RESPONSE, own_error),
		line(host_info, MESSAGE_TYPE_RESPONSE, failure(CallError::Denied)),
		line(
			host_info,
			MESSAGE_TYPE_RESPONSE,
			failure(CallError::HostFailure { reason: "no chain".to_string() }),
		),
		line(
			host_info,
			MESSAGE_TYPE_RESPONSE,
			failure(CallError::MalformedFrame { reason: "short".to_string() }),
		),
		line(host_info, MESSAGE_TYPE_RESPONSE, failure(CallError::Unsupported)),
		line(host_info, MESSAGE_TYPE_RESPONSE, failure(CallError::Cancelled)),
		line(host_info, MESSAGE_TYPE_RESPONSE, Vec::new()),
		line(host_info, MESSAGE_TYPE_CANCEL, Vec::new()),
		line(host_info, 9, Vec::new()),
		line(status, MESSAGE_TYPE_START, vec![1]),
		line(status, MESSAGE_TYPE_RECEIVE, vec![4; 5]),
		line(status, MESSAGE_TYPE_INTERRUPT, vec![0]),
		line(status, MESSAGE_TYPE_STOP, Vec::new()),
		line((250, 250), MESSAGE_TYPE_REQUEST, Vec::new()),
		line(PROTOCOL_ERROR_KEY, MESSAGE_TYPE_RESPONSE, protocol_error),
		line_of("one\ntwo", host_info, MESSAGE_TYPE_REQUEST, Vec::new()),
		FrameLine(&[0xff]).to_string(),
		format!("{} | {}", Direction::ToCore, Direction::ToScript),
	];

	assert_eq!(
		lines,
		[
			"system_host_info request \"r1\", 3 bytes",
			"system_host_info response ok \"r1\", 3 bytes",
			"system_host_info response failed with the method's own error \"r1\", 5 bytes",
			"system_host_info response denied \"r1\", 2 bytes",
			"system_host_info response failed in the host: \"no chain\" \"r1\", 11 bytes",
			"system_host_info response refused as malformed: \"short\" \"r1\", 8 bytes",
			"system_host_info response unsupported \"r1\", 2 bytes",
			"system_host_info response cancelled \"r1\", 2 bytes",
			"system_host_info response with an outcome that does not decode \"r1\", 0 bytes",
			"system_host_info cancel \"r1\", 0 bytes",
			"system_host_info leg 9 \"r1\", 0 bytes",
			"account_connection_status_subscribe start \"r1\", 1 bytes",
			"account_connection_status_subscribe item \"r1\", 5 bytes",
			"account_connection_status_subscribe interrupt ok \"r1\", 1 bytes",
			"account_connection_status_subscribe stop \"r1\", 0 bytes",
			"method 250/250 leg 0 \"r1\", 0 bytes",
			"protocol error UnsupportedMessage { trait_id: 9, method_id: 8 } \"r1\", 4 bytes",
			"system_host_info request \"one\\ntwo\", 0 bytes",
			"a frame that does not decode, 1 bytes",
			"script to core | core to script",
		]
	);
}
