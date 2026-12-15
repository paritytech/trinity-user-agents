use super::answer_chat_room_rule_call;
use crate::{
	host_logic::chat_rooms::prepare_chat_feed_update,
	latest::ChatFeedUpdate,
};
use parity_scale_codec::Encode;

// The web host encodes these bytes by hand, so the indices and the order of
// the arguments are pinned here, not only round-tripped.
#[test]
fn a_call_answers_under_the_index_of_its_call() {
	let update = ChatFeedUpdate::Deleted { message_id: "m1".into() };
	let mut prepare_call = vec![3];
	("chat-a".to_string(), update.clone()).encode_to(&mut prepare_call);
	let mut prepare_answer = vec![3];
	prepare_chat_feed_update("chat-a", update).encode_to(&mut prepare_answer);

	assert_eq!(answer_chat_room_rule_call(&prepare_call), Some(prepare_answer));
}

#[test]
fn bytes_that_are_not_one_call_of_the_three_have_no_answer() {
	// Index 6 is retired: it answers nothing.
	for call in [vec![6, 1], vec![6, 1, 0], vec![2, 0], vec![7, 1], vec![]] {
		assert_eq!(answer_chat_room_rule_call(&call), None, "{call:?}");
	}
}
