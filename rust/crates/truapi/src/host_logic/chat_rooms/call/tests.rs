use super::answer_chat_room_rule_call;
use crate::host_logic::chat_rooms::ChatRoomConfigDecision;
use parity_scale_codec::Encode;

// The web host encodes these bytes by hand, so the index and the order of the
// arguments are pinned here, not only round-tripped: no stored configuration,
// a request for `product_source`, a host that keeps both, the wire layout.
#[test]
fn a_call_answers_under_the_index_of_its_call() {
	assert_eq!(
		answer_chat_room_rule_call(&[5, 0, 1, 0, 1, 1, 0]),
		Some(
			[
				vec![5],
				ChatRoomConfigDecision::Store { config: vec![1, 0], discard_history: true }
					.encode(),
			]
			.concat()
		)
	);
}

// The core decides feed updates itself and a host decides a delete itself,
// so the indices of those rules answer nothing.
#[test]
fn bytes_that_are_not_one_configuration_call_have_no_answer() {
	for call in
		[vec![5, 0, 1, 0, 1, 1, 0, 0], vec![2, 0], vec![3, 0], vec![4, 0], vec![6, 1], vec![]]
	{
		assert_eq!(answer_chat_room_rule_call(&call), None, "{call:?}");
	}
}
