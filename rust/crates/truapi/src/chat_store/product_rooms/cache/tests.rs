use truapi::{
	ProductId,
	latest::{ChatFeedUpdate, ChatMessage, ChatMessageBody, ChatMessageOrigin, ChatMessageStatus},
};

use super::*;
use crate::chat_store::product_rooms::{WindowCacheEntry, WindowLimits};

const LIMITS: WindowLimits = WindowLimits { page_size: 2, window_limit: 4, page_run_limit: 3 };

fn key(room_id: &str) -> ProductRoomKey {
	ProductRoomKey { product_id: ProductId::for_test("example.dot"), room_id: room_id.to_owned() }
}

fn entry(ids: &[&str]) -> WindowCacheEntry {
	let messages = ids
		.iter()
		.map(|id| ChatMessage {
			message_id: (*id).to_owned(),
			origin: ChatMessageOrigin { participant_id: "contact".into() },
			timestamp: 1,
			body: ChatMessageBody::Text { text: "hi".into() },
			status: ChatMessageStatus::Delivered,
			reply: None,
			edited_at: None,
			reactions: Vec::new(),
			request: false,
		})
		.collect();
	WindowCacheEntry { messages, seen: None, reported_seen: None }
}

// A page kept under an earlier configuration of the room is not shown: the
// room may keep its messages in the host now, or in another product store.
#[test]
fn a_page_of_another_configuration_generation_is_gone() {
	let mut cache = ProductRoomCache::new(2);
	cache.store(key("lobby"), 1, entry(&["m1"]));
	assert_eq!(cache.entry(&key("lobby"), 1), Some(entry(&["m1"])));
	assert_eq!(cache.entry(&key("lobby"), 2), None);
	assert_eq!(cache.entry(&key("lobby"), 1), None, "the stale page was dropped");
}

#[test]
fn the_room_used_longest_ago_goes_first() {
	let mut cache = ProductRoomCache::new(2);
	cache.store(key("a"), 0, entry(&["m1"]));
	cache.store(key("b"), 0, entry(&["m2"]));
	assert!(cache.entry(&key("a"), 0).is_some());
	cache.store(key("c"), 0, entry(&["m3"]));
	assert_eq!(cache.entry(&key("b"), 0), None);
	assert!(cache.entry(&key("a"), 0).is_some());
	assert!(cache.entry(&key("c"), 0).is_some());
}

// A room the user opens next must not show a message the product deleted
// while its screen was closed, nor miss one it added.
#[test]
fn a_feed_update_changes_the_kept_page_of_a_closed_room() {
	let mut cache = ProductRoomCache::new(2);
	cache.store(key("lobby"), 0, entry(&["m1", "m2"]));
	cache.apply(&key("lobby"), ChatFeedUpdate::Deleted { message_id: "m1".into() }, LIMITS);
	cache.apply(&key("lobby"), ChatFeedUpdate::New(entry(&["m3"]).messages.remove(0)), LIMITS);
	cache.apply(&key("other"), ChatFeedUpdate::Deleted { message_id: "m2".into() }, LIMITS);
	assert_eq!(cache.entry(&key("lobby"), 0), Some(entry(&["m2", "m3"])));
	assert_eq!(cache.entry(&key("other"), 0), None, "a room with no page stays without one");
}
