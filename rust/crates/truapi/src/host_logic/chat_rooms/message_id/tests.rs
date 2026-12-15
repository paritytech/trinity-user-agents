use super::{chat_product_message_id, chat_stored_message_id};

// The web test host formats the id itself, and `chat-room-rules.test.ts` pins
// the same values. Change both together.
#[test]
fn a_pushed_message_is_stored_under_its_room() {
	assert_eq!(chat_stored_message_id("room-a", "m1"), "room-a/m1");
	assert_ne!(chat_stored_message_id("room-a", "m1"), chat_stored_message_id("room-b", "m1"));
}

#[test]
fn the_product_knows_a_stored_message_without_the_room_prefix() {
	assert_eq!(chat_product_message_id("room-a", "room-a/m1"), "m1");
	assert_eq!(chat_product_message_id("room-a", "room-a/x/y"), "x/y");
}

#[test]
fn a_host_made_message_keeps_its_id() {
	assert_eq!(chat_product_message_id("room-a", "3f2c-uuid"), "3f2c-uuid");
	assert_eq!(chat_product_message_id("room-a", "room-b/m1"), "room-b/m1");
	assert_eq!(chat_product_message_id("room-a", "room-ab"), "room-ab");
}
