use super::*;
use parity_scale_codec::Encode;

#[test]
fn a_call_answers_in_bytes_what_its_function_answers() {
	let call = ChatRoomRuleCall::StoredMessageCandidates {
		chat_key: "chat-a".into(),
		message_id: "m1".into(),
	};

	assert_eq!(
		answer_chat_room_rule_call(&call.encode()),
		Some(
			ChatRoomRuleAnswer::StoredMessageCandidates(vec!["chat-a/m1".into(), "m1".into()])
				.encode()
		)
	);
}

#[test]
fn bytes_that_are_not_one_complete_call_have_no_answer() {
	let mut call = ChatRoomRuleCall::DecideRoomDelete { hosted_by_product: true }.encode();
	call.push(0);

	assert_eq!(answer_chat_room_rule_call(&call), None);
	assert_eq!(answer_chat_room_rule_call(&[200]), None);
}
