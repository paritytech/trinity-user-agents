use super::answer_chat_room_rule_call;
use crate::{
	host_logic::chat_rooms::{ChatRoomDeleteDecision, chat_feed_lookup},
	latest::ChatFeedUpdate,
};
use parity_scale_codec::Encode;

// The web host encodes these bytes by hand, so the indices and the order of
// the arguments are pinned here, not only round-tripped.
#[test]
fn a_call_answers_under_the_index_of_its_call() {
	let update = ChatFeedUpdate::Deleted { message_id: "m1".into() };
	let mut lookup_call = vec![3];
	("chat-a".to_string(), update.clone()).encode_to(&mut lookup_call);
	let mut lookup_answer = vec![3];
	chat_feed_lookup("chat-a", update).encode_to(&mut lookup_answer);

	assert_eq!(answer_chat_room_rule_call(&lookup_call), Some(lookup_answer));
	assert_eq!(
		answer_chat_room_rule_call(&[6, 1]),
		Some([vec![6], ChatRoomDeleteDecision::Delete.encode()].concat())
	);
}

#[test]
fn bytes_that_are_not_one_call_of_the_four_have_no_answer() {
	for call in [vec![6, 1, 0], vec![2, 0], vec![7, 1], vec![]] {
		assert_eq!(answer_chat_room_rule_call(&call), None, "{call:?}");
	}
}
