use std::sync::Arc;

use futures::{FutureExt, StreamExt, executor::block_on, stream};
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

/// A worker that Pocket started opens its Chat subscription before Chat binds,
/// and only once. It must hear each binding's actions once, never an earlier
/// binding's, and stop at logout.
#[test]
fn a_subscription_opened_before_chat_binds_follows_each_binding_once() {
	let channel = Arc::new(ChatChannel::enabled());
	channel.set_enabled(false);
	let session = CancellationToken::default();
	let mut actions = channel.follow::<_, ()>(session.clone(), 1, |streams| streams.subscribe(1));
	assert!(
		actions.next().now_or_never().is_none(),
		"an unbound subscription waits, it does not end"
	);
	assert!(
		channel.streams(session.clone()).is_err(),
		"the host cannot publish while Chat is unbound"
	);

	channel.set_enabled(true);
	let first = channel.streams(session.clone()).expect("Chat is bound");
	first.publish(action("first")).unwrap();
	assert_eq!(block_on(actions.next()), Some(Ok(action("first"))));
	first.publish(action("unread at unbind")).unwrap();

	channel.set_enabled(false);
	assert!(
		actions.next().now_or_never().is_none(),
		"an unbinding drops the actions the worker had not read and keeps the subscription"
	);
	channel.set_enabled(true);
	let second = channel.streams(session.clone()).expect("Chat is bound again");
	assert!(first.publish(action("late")).is_err(), "an earlier binding cannot reach the worker");
	second.publish(action("fresh")).unwrap();
	assert_eq!(block_on(actions.next()), Some(Ok(action("fresh"))));
	assert!(actions.next().now_or_never().is_none(), "each action arrives once");

	session.cancel();
	assert_eq!(block_on(actions.next()), None, "a logout ends the subscription");
}

/// The actions buffered for the next connection stay with it, so a connection
/// that went away must not follow a later binding and drain them.
#[test]
fn a_detached_connection_stops_following_and_leaves_the_backlog() {
	let channel = Arc::new(ChatChannel::enabled());
	channel.set_enabled(false);
	let session = CancellationToken::default();
	let mut gone = channel.follow::<_, ()>(session.clone(), 1, |streams| streams.subscribe(1));
	assert!(gone.next().now_or_never().is_none(), "an unbound subscription waits");
	channel.detach(1);
	channel.set_enabled(true);
	channel.streams(session.clone()).unwrap().publish(action("kept")).unwrap();
	assert_eq!(block_on(gone.next()), None, "a detached connection's subscription ends");

	let mut next = channel.follow::<_, ()>(session, 2, |streams| streams.subscribe(2));
	assert_eq!(block_on(next.next()), Some(Ok(action("kept"))));
	channel.close();
	assert_eq!(block_on(next.next()), None, "closing the channel ends the subscription");
}

/// Subscriptions that a product opens while Chat is bound each hear every
/// action published after they opened, as plain subscriptions do.
#[test]
fn subscriptions_opened_while_bound_each_hear_the_next_action() {
	let channel = Arc::new(ChatChannel::enabled());
	let session = CancellationToken::default();
	let mut first = channel.follow::<_, ()>(session.clone(), 1, |streams| streams.subscribe(1));
	let mut second = channel.follow::<_, ()>(session.clone(), 2, |streams| streams.subscribe(2));
	channel.streams(session).unwrap().publish(action("both")).unwrap();
	assert_eq!(block_on(first.next()), Some(Ok(action("both"))));
	assert_eq!(block_on(second.next()), Some(Ok(action("both"))));
}

/// A connection can detach between finding the binding and subscribing to it.
/// It must still leave the buffered actions to the next connection.
#[test]
fn a_connection_detached_while_it_subscribes_leaves_the_backlog() {
	let channel = Arc::new(ChatChannel::enabled());
	let session = CancellationToken::default();
	channel.streams(session.clone()).unwrap().publish(action("kept")).unwrap();
	let racing = channel.clone();
	let mut gone = channel.follow::<_, ()>(session.clone(), 1, move |streams| {
		racing.detach(1);
		streams.subscribe(1)
	});
	assert_eq!(block_on(gone.next()), None, "a detached connection's subscription ends");

	let mut next = channel.follow::<_, ()>(session, 2, |streams| streams.subscribe(2));
	assert_eq!(block_on(next.next()), Some(Ok(action("kept"))));
}
