use futures::{StreamExt, executor::block_on, stream};
use truapi::{
	CancellationToken, Subscription,
	latest::{ChatActionPayload, ChatMessageContent, HostChatActionSubscribeItem},
};

use super::ChatChannel;

fn action(text: &str) -> HostChatActionSubscribeItem {
	HostChatActionSubscribeItem {
		peer: "peer".into(),
		room_id: "room".into(),
		payload: ChatActionPayload::MessagePosted(ChatMessageContent::Text { text: text.into() }),
	}
}

#[test]
fn unbinding_or_logout_ends_subscriptions_and_discards_the_backlog() {
	for logout in [false, true] {
		let channel = ChatChannel::enabled();
		channel.set_enabled(false);
		let mut session = CancellationToken::default();
		assert!(channel.streams(session.clone()).is_err(), "a card alone cannot open Chat");
		channel.set_enabled(true);
		let old = channel.streams(session.clone()).unwrap();
		let mut rooms = old.guard(Subscription::new(stream::iter([Ok::<_, ()>("old room")])));
		let mut actions = old.subscribe::<()>(1);
		channel.set_enabled(true);
		old.publish(action("still bound")).unwrap();
		assert_eq!(block_on(actions.next()), Some(Ok(action("still bound"))));
		old.publish(action("queued")).unwrap();
		channel.detach(1);
		old.publish(action("buffered")).unwrap();
		if logout {
			session.cancel();
			session = CancellationToken::default();
		} else {
			channel.set_enabled(false);
			assert!(
				channel.streams(session.clone()).is_err(),
				"unbound worker still serves Pocket only"
			);
			channel.set_enabled(true);
		}
		let active = channel.streams(session).unwrap();
		assert!(old.publish(action("late")).is_err(), "a stale publisher cannot queue actions");
		active.publish(action("fresh")).unwrap();
		assert_eq!(block_on(rooms.next()), None);
		assert_eq!(block_on(actions.next()), None);
		assert_eq!(block_on(active.subscribe::<()>(2).next()), Some(Ok(action("fresh"))));
	}
}
