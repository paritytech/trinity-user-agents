//! A transient loss of the Worker must not strand the room or its read receipts.

use std::{sync::Arc, task::Poll, time::Duration};

use futures::{channel::oneshot, executor};
use truapi::{
	CallError,
	latest::{
		ChatFeedUpdate, ChatMessage, ChatPageAnchor, ChatReactionSummary, ChatUserAction,
		ProductChatMessagesQueryResponse, ProductChatQueryError,
	},
};

use super::{ROOM, Screen, ScriptedProduct, contact, finish, kept_room, key, open, page, update};
use crate::{
	chat_store::{NativeProductRoomPage, ProductRoomPageAnswer, product_rooms},
	test_support,
	time::ManualTimer,
};

#[test]
fn a_screen_waiting_for_a_delete_cannot_restore_the_old_cache() {
	let (_dir, store, ctx, generation) = kept_room();
	let hub = store.product_rooms();
	let pending = Arc::default();
	let _events = hub.open(key(&ctx), Arc::clone(&pending));
	let before = product_rooms::WindowCacheEntry {
		messages: vec![contact("deleted")],
		seen: None,
		reported_seen: None,
	};
	hub.keep(key(&ctx), generation, before.clone(), &pending);
	hub.publish_feed(&key(&ctx), ChatFeedUpdate::Deleted { message_id: "deleted".into() });
	hub.keep(key(&ctx), generation, before, &pending);
	assert!(
		hub.kept(&key(&ctx), generation).unwrap().messages.is_empty(),
		"the pending event has already removed the cached message"
	);
}

fn unavailable() -> ProductRoomPageAnswer {
	Err(CallError::Domain(ProductChatQueryError::NotAvailable))
}

fn page_before(id: &str, cursor: &str) -> ProductRoomPageAnswer {
	Ok(ProductChatMessagesQueryResponse { messages: vec![contact(id)], next: Some(cursor.into()) })
}

fn advance(timer: &ManualTimer, seconds: u64) {
	test_support::wait_until(|| !timer.remaining().is_empty(), "recovery scheduled a pause");
	let pause = Duration::from_secs(seconds);
	assert_eq!(timer.remaining(), [pause]);
	timer.advance(pause);
}

#[test]
fn transient_failures_retry_the_same_page_without_closing_history() {
	let (_dir, store, ctx, _) = kept_room();
	let timer = Arc::new(ManualTimer::default());
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().extend([
		unavailable(),
		Err(CallError::HostFailure { reason: "offline".into() }),
		page_before("m3", "c2"),
		unavailable(),
		page_before("m2", "c1"),
		page(vec![contact("m1")]),
	]);
	assert!(store.product_rooms().install_link(product.clone()), "the room has a product");
	let screen = Arc::new(Screen::default());
	let room = finish(product_rooms::open_product_room_with_timer(
		&store,
		key(&ctx),
		screen.clone(),
		timer.clone(),
	))
	.unwrap();
	advance(&timer, 1);
	advance(&timer, 2);
	test_support::wait_until(|| screen.ready(), "the first page recovered without a reopen");
	assert_eq!(screen.ids(), ["m3"]);
	executor::block_on(async {
		let mut older = std::pin::pin!(room.load_older());
		assert!(futures::poll!(&mut older).is_pending(), "a temporary failure is not the end");
		advance(&timer, 1);
		assert_eq!(older.await, NativeProductRoomPage::Added { count: 1 });
	});
	assert_eq!(finish(room.load_older()), NativeProductRoomPage::Added { count: 1 });
	test_support::wait_until(|| screen.ids() == ["m1", "m2", "m3"], "history remained open");
	let anchors: Vec<ChatPageAnchor> =
		product.asked.lock().unwrap().iter().map(|query| query.anchor.clone()).collect();
	assert_eq!(
		anchors,
		[None, None, None, Some("c2"), Some("c2"), Some("c1")]
			.map(|cursor| ChatPageAnchor::Before { cursor: cursor.map(str::to_owned) })
	);
}

// The retried newest page holds the changes that arrived before the retry, so
// the window applies only later ones, and a peer's reaction counts once.
#[test]
fn a_retried_first_page_takes_only_the_changes_after_the_retry() {
	let (_dir, store, ctx, _) = kept_room();
	let timer = Arc::new(ManualTimer::default());
	let product = Arc::new(ScriptedProduct::default());
	let reacted =
		ChatReactionSummary {
			emoji: "👍".into(), count: 1, reacted_by_user: false, unseen: true
		};
	let mut reacted_to = contact("m1");
	reacted_to.reactions.push(reacted.clone());
	let retried = vec![reacted_to, contact("m2")];
	product.pages.lock().unwrap().extend([
		unavailable(),
		Ok(ProductChatMessagesQueryResponse { messages: retried, next: None }),
	]);
	assert!(store.product_rooms().install_link(product.clone()), "the room has a product");
	let screen = Arc::new(Screen::default());
	let _room = finish(product_rooms::open_product_room_with_timer(
		&store,
		key(&ctx),
		screen.clone(),
		timer.clone(),
	))
	.unwrap();
	test_support::wait_until(|| !timer.remaining().is_empty(), "the first attempt failed");
	update(
		&store,
		&ctx,
		ROOM,
		ChatFeedUpdate::ReactionPlaced {
			message_id: "m1".into(),
			participant_id: "peer".into(),
			emoji: "👍".into(),
		},
	)
	.unwrap();
	update(&store, &ctx, ROOM, ChatFeedUpdate::New(contact("m2"))).unwrap();
	test_support::wait_until(|| screen.ids() == ["m2"], "the window took both changes in order");
	advance(&timer, 1);
	test_support::wait_until(|| screen.ready(), "the retried newest page shows");
	assert_eq!(screen.ids(), ["m1", "m2"]);
	assert_eq!(screen.last().unwrap().messages[0].message.reactions, [reacted]);
}

// A retried page holds the changes that arrived before the retry, so the
// window applies only later ones, and a peer's reaction counts once.
#[test]
fn a_retried_older_page_takes_only_the_changes_after_the_retry() {
	let (_dir, store, ctx, _) = kept_room();
	let timer = Arc::new(ManualTimer::default());
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().extend([page_before("m3", "c2"), unavailable()]);
	assert!(store.product_rooms().install_link(product.clone()), "the room has a product");
	let screen = Arc::new(Screen::default());
	let room = finish(product_rooms::open_product_room_with_timer(
		&store,
		key(&ctx),
		screen.clone(),
		timer.clone(),
	))
	.unwrap();
	test_support::wait_until(|| screen.ready(), "the newest page shows");
	let reaction = |message_id: &str, emoji: &str| ChatFeedUpdate::ReactionPlaced {
		message_id: message_id.into(),
		participant_id: "peer".into(),
		emoji: emoji.into(),
	};
	let reacted =
		ChatReactionSummary {
			emoji: "👍".into(), count: 1, reacted_by_user: false, unseen: true
		};
	let mut retried = contact("m2");
	retried.reactions.push(reacted.clone());
	let mut older = std::pin::pin!(room.load_older());
	assert!(
		executor::block_on(async { futures::poll!(&mut older) }).is_pending(),
		"the first attempt failed"
	);
	update(&store, &ctx, ROOM, reaction("m2", "👍")).unwrap();
	update(&store, &ctx, ROOM, reaction("m3", "🎉")).unwrap();
	test_support::wait_until(
		|| {
			screen.last().is_some_and(|window| {
				window.messages.iter().any(|shown| !shown.message.reactions.is_empty())
			})
		},
		"the window took both reactions in order",
	);
	product
		.pages
		.lock()
		.unwrap()
		.push(Ok(ProductChatMessagesQueryResponse { messages: vec![retried], next: None }));
	advance(&timer, 1);
	assert_eq!(finish(older), NativeProductRoomPage::Added { count: 1 });
	test_support::wait_until(|| screen.ids() == ["m2", "m3"], "the retried page shows");
	assert_eq!(screen.last().unwrap().messages[0].message.reactions, [reacted]);
}

#[test]
fn dropping_an_older_or_newer_query_releases_the_edge_on_the_same_screen() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().push(page_before("newest", "previous"));
	let (room, screen) = open(&store, &ctx, &product);
	test_support::wait_until(|| screen.ready(), "the newest page shows");
	let cancel = |query: futures::future::BoxFuture<'_, NativeProductRoomPage>| {
		let (answer, pending) = oneshot::channel();
		*product.pending_page.lock().unwrap() = Some(pending);
		executor::block_on(async {
			let mut query = query;
			assert!(futures::poll!(&mut query).is_pending(), "the Worker owes a page");
		});
		assert!(answer.is_canceled(), "dropping the request released the pending query");
	};
	cancel(Box::pin(room.load_older()));
	let limits = product_rooms::WindowLimits::SCREEN;
	let size = usize::try_from(limits.page_size).unwrap();
	for index in 0..limits.window_limit / size {
		let messages: Vec<ChatMessage> =
			(0..size).map(|item| contact(&format!("m{index}-{item}"))).collect();
		product.pages.lock().unwrap().push(Ok(ProductChatMessagesQueryResponse {
			messages,
			next: Some(format!("cursor-{index}")),
		}));
		assert_eq!(
			finish(room.load_older()),
			NativeProductRoomPage::Added { count: limits.page_size }
		);
	}
	cancel(Box::pin(room.load_newer()));
	product.pages.lock().unwrap().push(page_before("newest", "previous"));
	assert_eq!(finish(room.load_newer()), NativeProductRoomPage::Added { count: 1 });
}

#[test]
fn one_caller_waits_for_the_remaining_failed_page_pause_while_another_gets_busy() {
	let (_dir, store, ctx, _) = kept_room();
	let timer = Arc::new(ManualTimer::default());
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().extend([
		page_before("m2", "c1"),
		Err(CallError::Denied),
		page(vec![contact("m1")]),
	]);
	assert!(store.product_rooms().install_link(product.clone()), "the room has a product");
	let screen = Arc::new(Screen::default());
	let room = finish(product_rooms::open_product_room_with_timer(
		&store,
		key(&ctx),
		screen.clone(),
		timer.clone(),
	))
	.unwrap();
	test_support::wait_until(|| screen.ready(), "the newest page shows");
	assert_eq!(finish(room.load_older()), NativeProductRoomPage::Unavailable);
	executor::block_on(async {
		let mut cancelled = std::pin::pin!(room.load_older());
		assert!(futures::poll!(&mut cancelled).is_pending(), "the first caller starts the pause");
	});
	timer.advance(Duration::from_millis(300));
	executor::block_on(async {
		let mut waiting = std::pin::pin!(room.load_older());
		assert!(futures::poll!(&mut waiting).is_pending(), "the core owns the pause");
		assert_eq!(room.load_older().await, NativeProductRoomPage::Busy);
		assert_eq!(product.asked.lock().unwrap().len(), 2);
		assert_eq!(timer.remaining().last(), Some(&Duration::from_millis(700)));
		timer.advance(Duration::from_millis(700));
		assert_eq!(waiting.await, NativeProductRoomPage::Added { count: 1 });
	});
	assert_eq!(product.asked.lock().unwrap().len(), 3);
}

#[test]
fn closing_during_backoff_cancels_the_older_query() {
	let (_dir, store, ctx, _) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	product.pages.lock().unwrap().extend([page_before("m2", "c1"), unavailable()]);
	let (room, screen) = open(&store, &ctx, &product);
	test_support::wait_until(|| screen.ready(), "the newest page shows");
	executor::block_on(async {
		let mut older = std::pin::pin!(room.load_older());
		assert!(futures::poll!(&mut older).is_pending(), "the failed page is waiting to retry");
		room.close_room();
		assert_eq!(futures::poll!(&mut older), Poll::Ready(NativeProductRoomPage::Failed));
	});
	assert_eq!(product.asked.lock().unwrap().len(), 2);
}

#[test]
fn a_delete_reaches_the_cached_page_even_when_the_screen_has_evicted_it() {
	let (_dir, store, ctx, generation) = kept_room();
	let product = Arc::new(ScriptedProduct::default());
	let limits = product_rooms::WindowLimits::SCREEN;
	let size = usize::try_from(limits.page_size).unwrap();
	let pages = limits.window_limit / size;
	product.pages.lock().unwrap().push(page_before("deleted", "older"));
	for index in 0..pages {
		let messages: Vec<ChatMessage> =
			(0..size).map(|item| contact(&format!("m{index}-{item}"))).collect();
		product.pages.lock().unwrap().push(Ok(ProductChatMessagesQueryResponse {
			messages,
			next: Some(format!("cursor-{index}")),
		}));
	}
	let (room, screen) = open(&store, &ctx, &product);
	test_support::wait_until(|| screen.ready(), "the newest page was cached");
	for _ in 0..pages {
		assert_eq!(
			finish(room.load_older()),
			NativeProductRoomPage::Added { count: limits.page_size }
		);
	}
	test_support::wait_until(
		|| screen.ids().len() == limits.window_limit,
		"the newest page was evicted",
	);
	let hub = store.product_rooms();
	assert_eq!(hub.kept(&key(&ctx), generation).unwrap().messages, [contact("deleted")]);
	update(&store, &ctx, ROOM, ChatFeedUpdate::Deleted { message_id: "deleted".into() }).unwrap();
	room.close_room();
	let (_answer, pending) = oneshot::channel();
	*product.pending_page.lock().unwrap() = Some(pending);
	let reopened = Arc::new(Screen::default());
	let _room =
		finish(product_rooms::open_product_room(&store, key(&ctx), reopened.clone())).unwrap();
	test_support::wait_until(|| reopened.last().is_some(), "the cached window was shown");
	assert!(reopened.ids().is_empty(), "the deleted message must not reappear");
}

#[test]
fn seen_retries_twice_and_a_new_mark_supersedes_a_failed_one() {
	let (_dir, store, ctx, generation) = kept_room();
	let timer = Arc::new(ManualTimer::default());
	let product = Arc::new(ScriptedProduct::default());
	product
		.pages
		.lock()
		.unwrap()
		.push(page(vec![contact("first"), contact("next")]));
	let (answer, pending) = oneshot::channel();
	*product.pending_action.lock().unwrap() = Some(pending);
	product
		.answers
		.lock()
		.unwrap()
		.extend([Err(CallError::Cancelled), Err(CallError::Cancelled)]);
	let hub = store.product_rooms();
	assert!(hub.install_link(product.clone()), "the room has a product");
	let screen = Arc::new(Screen::default());
	let room = finish(product_rooms::open_product_room_with_timer(
		&store,
		key(&ctx),
		screen.clone(),
		timer.clone(),
	))
	.unwrap();
	test_support::wait_until(|| screen.ready(), "the room shows two messages");
	room.mark_seen(vec!["first".into()]);
	test_support::wait_until(
		|| !product.acted.lock().unwrap().is_empty(),
		"the first mark is pending",
	);
	room.mark_seen(vec!["next".into()]);
	answer.send(Err(CallError::Cancelled)).unwrap();
	advance(&timer, 3);
	advance(&timer, 3);
	test_support::wait_until(
		|| {
			hub.kept(&key(&ctx), generation)
				.unwrap()
				.reported_seen
				.is_some_and(|mark| mark.message_id == "next")
		},
		"the newest receipt reached the product",
	);
	let expected = ["first", "next", "next", "next"]
		.map(|id| (generation, ChatUserAction::Seen { message_id: id.into() }));
	assert_eq!(*product.acted.lock().unwrap(), expected);
}
