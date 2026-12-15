use super::answer_chat_room_rule_call;
use crate::host_logic::chat_rooms::ChatRoomDeleteDecision;
use parity_scale_codec::Encode;

// The web host encodes these bytes by hand, so the indices and the order of
// the arguments are pinned here, not only round-tripped.
#[test]
fn a_call_answers_under_the_index_of_its_call() {
	assert_eq!(
		answer_chat_room_rule_call(&[6, 1]),
		Some([vec![6], ChatRoomDeleteDecision::Delete.encode()].concat())
	);
}

// The core decides feed updates itself, so the indices of the feed rules
// answer nothing.
#[test]
fn bytes_that_are_not_one_call_of_the_two_have_no_answer() {
	for call in [vec![6, 1, 0], vec![2, 0], vec![3, 0], vec![4, 0], vec![7, 1], vec![]] {
		assert_eq!(answer_chat_room_rule_call(&call), None, "{call:?}");
	}
}
