use truapi::latest::{
	ChatFeedUpdate, ChatMessage, ChatMessageBody, ChatMessageOrigin, ChatMessageStatus,
	ChatPageAnchor, ChatReactionSummary, ChatUserAction, ProductChatMessagesQueryResponse,
};

use super::*;

const SMALL: WindowLimits = WindowLimits { page_size: 2, window_limit: 4, page_run_limit: 3 };

fn message(id: &str, from: &str, status: ChatMessageStatus) -> ChatMessage {
	ChatMessage {
		message_id: id.to_owned(),
		origin: ChatMessageOrigin { participant_id: from.to_owned() },
		timestamp: id.trim_start_matches('m').parse().unwrap_or(0),
		body: ChatMessageBody::Text { text: format!("text of {id}") },
		status,
		reply: None,
		edited_at: None,
		reactions: Vec::new(),
		request: false,
	}
}

fn contact(id: &str) -> ChatMessage {
	message(id, "contact", ChatMessageStatus::Delivered)
}

fn page(ids: &[&str], next: Option<&str>) -> ProductChatMessagesQueryResponse {
	ProductChatMessagesQueryResponse {
		messages: ids.iter().map(|id| contact(id)).collect(),
		next: next.map(str::to_owned),
	}
}

fn before(cursor: &str) -> ChatPageAnchor {
	ChatPageAnchor::Before { cursor: Some(cursor.to_owned()) }
}

fn ids(window: &ProductRoomWindow) -> Vec<String> {
	window.messages().into_iter().map(|shown| shown.message.message_id).collect()
}

fn opened(ids: &[&str], next: Option<&str>) -> ProductRoomWindow {
	let mut window = ProductRoomWindow::new(SMALL);
	assert!(window.start_first_page(), "the initial page is not pending yet");
	assert!(window.take_first_page(page(ids, next)), "the initial page has no competing updates");
	window
}

// The first page leaves the contact's messages unread, so the screen can draw
// where the unread messages start, and older pages wait for it.
#[test]
fn the_first_page_shows_the_newest_messages_still_unread() {
	let mut window = ProductRoomWindow::new(SMALL);
	assert_eq!(window.older_anchor(), None, "no older page before the newest one");
	assert!(window.start_first_page(), "the newest page is not pending yet");
	assert!(window.take_first_page(page(&["m3", "m4"], Some("c2"))), "the newest page fits");
	let unread: Vec<bool> = window.messages().iter().map(|shown| shown.unread).collect();
	assert_eq!((ids(&window), unread), (vec!["m3".into(), "m4".into()], vec![true, true]));
	assert_eq!(window.older_anchor(), Some(before("c2")));
}

#[test]
fn a_reload_replays_only_concurrent_changes_including_seen_reactions() {
	let mut window = opened(&["cached", "m2"], None);
	assert!(window.start_first_page(), "the screen is reloading");
	let (_, reaction) = window.begin_reaction("m2", "👍".into()).unwrap();
	window.accept(reaction);
	window.apply(ChatFeedUpdate::ReactionPlaced {
		message_id: "m2".into(),
		participant_id: "contact".into(),
		emoji: "👍".into(),
	});
	let mark = window.mark_seen(&["m2".into()]).unwrap();
	window.seen_reported(mark.clone());
	assert!(!window.start_first_page(), "a concurrent reload must not reset the feed");
	window.insert_live(contact("m3"));
	let mut history = page(&["m1", "m2"], Some("c0"));
	history.messages[1].request = true;
	assert!(window.take_first_page(history), "the changes fit in one window");
	assert_eq!(ids(&window), ["m1", "m2", "m3"]);
	let mut expected = contact("m2");
	expected.request = true;
	expected.reactions.push(ChatReactionSummary {
		emoji: "👍".into(),
		count: 2,
		reacted_by_user: true,
		unseen: false,
	});
	assert_eq!(
		window.cache_entry(),
		Some(WindowCacheEntry {
			messages: vec![expected, contact("m3")],
			seen: Some(mark.clone()),
			reported_seen: Some(mark),
		})
	);
	assert_eq!(window.older_anchor(), Some(before("c0")));
	assert_eq!(window.pages.last().unwrap().anchor, super::newest_anchor());
}

#[test]
fn a_burst_past_the_limit_rejects_stale_history_instead_of_replaying_a_partial_feed() {
	let mut window = ProductRoomWindow::new(SMALL);
	assert!(window.start_first_page(), "the first query is pending");
	for index in 0..12 {
		window.insert_live(contact(&format!("m{index}")));
	}
	window.remove("deleted");
	assert!(matches!(window.first_page, PageQuery::Overflow), "the feed is bounded");
	assert!(!window.take_first_page(page(&["deleted"], None)), "the deletion cannot be replayed");
	assert_eq!(ids(&window), ["m8", "m9", "m10", "m11"]);
	assert!(window.start_first_page(), "the next reload starts with a fresh feed");
	assert!(window.take_first_page(page(&["m11", "m12"], Some("c10"))), "a fresh page fits");
	assert_eq!(ids(&window), ["m11", "m12"]);
}

// A window keeps at most its limit, and the user scrolling back gets the
// dropped page again from the request that gave it.
#[test]
fn a_page_at_one_end_drops_pages_at_the_other_and_asks_them_again() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	assert_eq!(window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2"))), Some(2));
	assert_eq!(window.take_older_page(before("c2"), page(&["m1", "m2"], None)), Some(2));
	assert_eq!(ids(&window), ["m1", "m2", "m3", "m4"]);
	assert!(!window.is_at_newest_end(), "the newest page was dropped");
	assert_eq!(window.older_anchor(), None, "the oldest page has no cursor");

	let mut run = window.newer_run().expect("a newer page was dropped");
	assert_eq!(run.request(), &ChatPageAnchor::Before { cursor: None });
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m5", "m6"], Some("c4"))),
		NewerStep::Added(2)
	);
	assert_eq!(ids(&window), ["m3", "m4", "m5", "m6"]);
	assert!(window.is_at_newest_end());
	assert_eq!(window.older_anchor(), Some(before("c2")), "the dropped older page comes back");
}

// The newest page gains messages while it is out of the window. The run asks
// older pages until one meets the window, so no message goes missing between.
#[test]
fn a_newer_run_closes_the_gap_to_the_window() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	window.take_older_page(before("c2"), page(&["m1", "m2"], None));
	let mut run = window.newer_run().expect("a newer page was dropped");
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m9", "m10"], Some("c8"))),
		NewerStep::AskAgain
	);
	assert_eq!(run.request(), &before("c8"));
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m7", "m8"], Some("c6"))),
		NewerStep::AskAgain
	);
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m5", "m6"], Some("c4"))),
		NewerStep::Added(6)
	);
	assert_eq!(ids(&window), ["m7", "m8", "m9", "m10"]);
}

#[test]
fn a_gap_that_does_not_close_restarts_the_window_from_the_newest_pages() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	window.take_older_page(before("c2"), page(&["m1", "m2"], None));
	let mut run = window.newer_run().expect("a newer page was dropped");
	for (newest, next) in [(["m19", "m20"], "c18"), (["m17", "m18"], "c16")] {
		assert_eq!(
			window.take_newer_page(&mut run, page(&newest, Some(next))),
			NewerStep::AskAgain
		);
	}
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m15", "m16"], Some("c14"))),
		NewerStep::Added(6)
	);
	assert_eq!(ids(&window), ["m17", "m18", "m19", "m20"]);
	assert!(window.is_at_newest_end());
	assert_eq!(window.older_anchor(), Some(before("c16")));
}

// The product can answer a page with what it held before a change the feed
// already brought. The window applies the change to the messages the page adds.
#[test]
fn a_newer_run_cannot_bring_back_a_message_deleted_while_its_pages_loaded() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	window.take_older_page(before("c2"), page(&["m1", "m2"], None));
	let mut run = window.newer_run().expect("a newer page was dropped");
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m7", "m8"], Some("c6"))),
		NewerStep::AskAgain
	);
	window.remove("m7");
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m5", "m6"], Some("c4"))),
		NewerStep::Added(3)
	);
	assert_eq!(ids(&window), ["m5", "m6", "m8"]);
}

#[test]
fn an_older_page_takes_the_changes_that_arrived_while_it_loaded_once() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	assert_eq!(window.start_older_page(), Some(before("c4")));
	window.remove("m3");
	let edited = ChatMessageBody::Text { text: "edited".into() };
	window.apply(ChatFeedUpdate::Edited {
		message_id: "m4".into(),
		body: edited.clone(),
		edited_at: 9,
	});
	window.apply(ChatFeedUpdate::ReactionPlaced {
		message_id: "m5".into(),
		participant_id: "peer".into(),
		emoji: "👍".into(),
	});
	assert_eq!(window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2"))), Some(1));
	assert_eq!(ids(&window), ["m4", "m5", "m6"]);
	assert_eq!(held(&window, "m4").map(|message| message.body), Some(edited));
	let counts: Vec<u32> = held(&window, "m5")
		.map(|message| message.reactions.iter().map(|reaction| reaction.count).collect())
		.unwrap_or_default();
	assert_eq!(counts, [1], "the window applied the peer's reaction live, only once");
}

// While the window is away from the newest messages, a live message waits for
// the run that brings the newest page back, even if that page predates it.
#[test]
fn a_newer_run_shows_a_live_message_that_arrived_while_it_loaded() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	window.take_older_page(before("c2"), page(&["m1", "m2"], None));
	let mut run = window.newer_run().expect("a newer page was dropped");
	window.insert_live(contact("m7"));
	assert!(!window.contains("m7"), "the newest end is out of the window");
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m5", "m6"], Some("c4"))),
		NewerStep::Added(2)
	);
	assert_eq!(ids(&window), ["m5", "m6", "m7"]);
	assert!(window.is_at_newest_end());
}

// A page for an older end the window has left would sit before a gap.
#[test]
fn an_older_page_for_an_end_the_window_left_is_refused() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	assert_eq!(window.start_older_page(), Some(before("c2")));
	window.insert_live(contact("m7"));
	assert_eq!(window.take_older_page(before("c2"), page(&["m1", "m2"], None)), None);
	assert_eq!(ids(&window), ["m5", "m6", "m7"]);
	assert_eq!(window.older_anchor(), Some(before("c4")), "the dropped page comes back first");

	let mut reloaded = opened(&["m5", "m6"], Some("c4"));
	assert_eq!(reloaded.start_older_page(), Some(before("c4")));
	assert!(reloaded.start_first_page(), "the screen reloads");
	assert!(reloaded.take_first_page(page(&["m7", "m8"], Some("c6"))));
	assert_eq!(reloaded.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2"))), None);
	assert_eq!(ids(&reloaded), ["m7", "m8"]);
	assert_eq!(reloaded.older_anchor(), Some(before("c6")));
}

// An older page that drops the newest page of the window moves its newer end,
// so a run started before it asks again from there.
#[test]
fn a_newer_run_restarts_after_an_older_page_moves_the_newer_end() {
	let mut window = opened(&["m7", "m8"], Some("c6"));
	window.take_older_page(before("c6"), page(&["m5", "m6"], Some("c4")));
	window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	let mut stale = window.newer_run().expect("a newer page was dropped");
	assert_eq!(window.take_older_page(before("c2"), page(&["m1", "m2"], None)), Some(2));
	assert_eq!(
		window.take_newer_page(&mut stale, page(&["m7", "m8"], Some("c6"))),
		NewerStep::Stale
	);
	assert_eq!(ids(&window), ["m1", "m2", "m3", "m4"]);
	let mut run = window.newer_run().expect("the newer end moved back one page");
	assert_eq!(run.request(), &before("c6"));
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m5", "m6"], Some("c4"))),
		NewerStep::Added(2)
	);
	assert_eq!(ids(&window), ["m3", "m4", "m5", "m6"]);
	assert!(!window.is_at_newest_end());
}

// A reload replaces the newest page a run was bringing back, even when older
// pages then rebuild the same newer end.
#[test]
fn a_newer_run_asked_before_a_reload_is_stale() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	window.take_older_page(before("c2"), page(&["m1", "m2"], None));
	let mut stale = window.newer_run().expect("a newer page was dropped");
	assert!(window.start_first_page(), "the screen reloads");
	assert!(window.take_first_page(page(&["m7", "m8"], Some("c6"))));
	window.take_older_page(before("c6"), page(&["m5", "m6"], Some("c4")));
	window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	assert_eq!(
		window.take_newer_page(&mut stale, page(&["m5", "m6"], Some("c4"))),
		NewerStep::Stale
	);
	assert_eq!(ids(&window), ["m3", "m4", "m5", "m6"]);
	assert!(!window.is_at_newest_end(), "m7 and m8 are still to come");
}

// Changes apply before the window limit, so the deletions a late page brings
// cost no message the window has room for.
#[test]
fn a_late_page_drops_no_message_for_its_own_deletions() {
	let mut window = opened(&["m3", "m4", "m5"], Some("c2"));
	assert_eq!(window.start_older_page(), Some(before("c2")));
	window.remove("m1");
	window.remove("m2");
	assert_eq!(window.take_older_page(before("c2"), page(&["m1", "m2"], None)), Some(0));
	assert_eq!(ids(&window), ["m3", "m4", "m5"]);
	assert!(window.is_at_newest_end());
}

// A page asked after a change already holds it, so a run applies a change
// only to the pages it asked before the change.
#[test]
fn a_newer_run_applies_a_change_only_to_pages_asked_before_it() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	window.take_older_page(before("c2"), page(&["m1", "m2"], None));
	let mut run = window.newer_run().expect("a newer page was dropped");
	window.apply(ChatFeedUpdate::ReactionPlaced {
		message_id: "m5".into(),
		participant_id: "peer".into(),
		emoji: "👍".into(),
	});
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m7", "m8"], Some("c6"))),
		NewerStep::AskAgain
	);
	let reacted =
		ChatReactionSummary {
			emoji: "👍".into(), count: 1, reacted_by_user: false, unseen: true
		};
	let mut later = page(&["m5", "m6"], Some("c4"));
	later.messages[0].reactions.push(reacted.clone());
	assert_eq!(window.take_newer_page(&mut run, later), NewerStep::Added(4));
	assert_eq!(ids(&window), ["m5", "m6", "m7", "m8"]);
	assert_eq!(held(&window, "m5").map(|message| message.reactions), Some(vec![reacted]));
}

// The count of a run is the messages it brought, even when a live message then
// pushes some of them out of the window.
#[test]
fn a_newer_run_counts_the_messages_a_live_message_pushes_out() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	window.take_older_page(before("c2"), page(&["m1", "m2"], None));
	let mut run = window.newer_run().expect("a newer page was dropped");
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m7", "m8"], Some("c6"))),
		NewerStep::AskAgain
	);
	window.insert_live(contact("m9"));
	assert_eq!(
		window.take_newer_page(&mut run, page(&["m5", "m6"], Some("c4"))),
		NewerStep::Added(4)
	);
	assert_eq!(ids(&window), ["m7", "m8", "m9"]);
	assert!(window.is_at_newest_end());
}

// A message that reuses the id of a deleted one is another message, so the
// count of the page loses the deleted one once.
#[test]
fn an_edge_page_counts_a_deletion_once_when_a_live_message_reuses_its_id() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	assert_eq!(window.start_older_page(), Some(before("c4")));
	window.remove("m3");
	window.insert_live(contact("m3"));
	window.remove("m3");
	assert_eq!(window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2"))), Some(1));
	assert_eq!(ids(&window), ["m4", "m5", "m6"]);
}

#[test]
fn an_edge_page_after_more_changes_than_the_window_keeps_is_asked_again() {
	let mut window = opened(&["m5", "m6"], Some("c4"));
	assert_eq!(window.start_older_page(), Some(before("c4")));
	for _ in 0..=SMALL.window_limit {
		window.apply(ChatFeedUpdate::StatusChanged {
			message_id: "m3".into(),
			status: ChatMessageStatus::Read,
		});
	}
	assert_eq!(window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2"))), None);
	assert_eq!(ids(&window), ["m5", "m6"]);
	assert_eq!(window.start_older_page(), Some(before("c4")), "the next request starts afresh");
	assert_eq!(window.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2"))), Some(2));
}

// The product orders its messages, so a live message goes last. While the
// newest pages are out of the window it comes back with them instead.
#[test]
fn a_live_message_goes_last_only_at_the_newest_end() {
	let mut window = opened(&["m3", "m4"], None);
	window.apply(ChatFeedUpdate::New(contact("m1")));
	assert_eq!(ids(&window), ["m3", "m4", "m1"]);

	let mut scrolled = opened(&["m5", "m6"], Some("c4"));
	scrolled.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	scrolled.take_older_page(before("c2"), page(&["m1", "m2"], None));
	scrolled.apply(ChatFeedUpdate::New(contact("m7")));
	assert!(!scrolled.contains("m7"));
}

#[test]
fn live_messages_past_the_limit_drop_the_oldest() {
	let mut window = opened(&["m1", "m2"], Some("c0"));
	for id in ["m3", "m4", "m5"] {
		window.insert_live(contact(id));
	}
	assert_eq!(ids(&window), ["m2", "m3", "m4", "m5"]);
	assert_eq!(window.older_anchor(), Some(before("c0")), "the page keeps its cursor");
}

#[test]
fn feed_updates_change_the_window_in_place() {
	let mut window = opened(&["m1", "m2"], None);
	window.apply(ChatFeedUpdate::Edited {
		message_id: "m1".into(),
		body: ChatMessageBody::Text { text: "edited".into() },
		edited_at: 9,
	});
	window.apply(ChatFeedUpdate::StatusChanged {
		message_id: "m2".into(),
		status: ChatMessageStatus::Read,
	});
	for participant_id in ["a", "b", "user", "user"] {
		window.apply(ChatFeedUpdate::ReactionPlaced {
			message_id: "m2".into(),
			participant_id: participant_id.into(),
			emoji: "👍".into(),
		});
	}
	window.apply(ChatFeedUpdate::Deleted { message_id: "m9".into() });

	let mut expected_first = contact("m1");
	expected_first.body = ChatMessageBody::Text { text: "edited".into() };
	expected_first.edited_at = Some(9);
	let mut expected_second = message("m2", "contact", ChatMessageStatus::Read);
	expected_second.reactions = vec![ChatReactionSummary {
		emoji: "👍".into(),
		count: 3,
		reacted_by_user: true,
		unseen: true,
	}];
	let shown: Vec<ChatMessage> =
		window.messages().into_iter().map(|shown| shown.message).collect();
	assert_eq!(shown, [expected_first, expected_second]);

	window.apply(ChatFeedUpdate::Deleted { message_id: "m1".into() });
	assert_eq!(ids(&window), ["m2"]);
}

// The user has one reaction on a message, and a refused reaction puts back
// the message as it was.
#[test]
fn a_new_reaction_of_the_user_replaces_the_one_before_until_undone() {
	let mut window = opened(&["m1"], None);
	let (_, _) = window.begin_reaction("m1", "👍".into()).expect("the window holds m1");
	let before_change = held(&window, "m1");
	let (action, undo) = window.begin_reaction("m1", "🎉".into()).expect("the window holds m1");
	assert_eq!(
		action,
		ChatUserAction::ReactionPlaced { message_id: "m1".into(), emoji: "🎉".into() }
	);
	let emojis: Vec<String> = held(&window, "m1")
		.map(|message| message.reactions.iter().map(|reaction| reaction.emoji.clone()).collect())
		.unwrap_or_default();
	assert_eq!(emojis, ["🎉"]);
	window.undo(undo);
	assert_eq!(held(&window, "m1"), before_change);

	let (removal, _) = window.begin_reaction("m1", "👍".into()).expect("the window holds m1");
	assert_eq!(
		removal,
		ChatUserAction::ReactionRemoved { message_id: "m1".into(), emoji: "👍".into() }
	);
	assert!(window.begin_reaction("m9", "👍".into()).is_none());
}

#[test]
fn a_refused_edit_preserves_receipts_and_other_fields_in_the_window_and_cache() {
	let mut window = opened(&["m1"], None);
	let (_, edit) = window.begin_edit("m1", "pending".into(), 9).unwrap();
	let (_, reaction) = window.begin_reaction("m1", "👍".into()).unwrap();
	window.apply(ChatFeedUpdate::StatusChanged {
		message_id: "m1".into(),
		status: ChatMessageStatus::Read,
	});
	let mut expected = message("m1", "contact", ChatMessageStatus::Read);
	assert_eq!(window.cache_entry().unwrap().messages, [expected.clone()]);
	window.accept(reaction);
	window.undo(edit);
	expected.reactions = vec![ChatReactionSummary {
		emoji: "👍".into(),
		count: 1,
		reacted_by_user: true,
		unseen: false,
	}];
	assert_eq!(window.cache_entry().unwrap().messages, [expected.clone()]);
	assert_eq!(held(&window, "m1"), Some(expected));
}

#[test]
fn overlapping_refusals_reveal_only_the_last_accepted_edit_even_across_a_reload() {
	let mut window = opened(&["m1"], None);
	assert!(window.start_first_page(), "the snapshot predates these edits");
	let (_, accepted) = window.begin_edit("m1", "accepted".into(), 5).unwrap();
	let (_, earlier) = window.begin_edit("m1", "rejected".into(), 6).unwrap();
	let (_, latest) = window.begin_edit("m1", "latest".into(), 6).unwrap();
	window.accept(accepted);
	window.undo(earlier);
	assert!(window.take_first_page(page(&["m1"], None)), "the delayed page arrives");
	assert_eq!(held(&window, "m1").unwrap().body, ChatMessageBody::Text { text: "latest".into() });
	window.undo(latest);
	let mut expected = contact("m1");
	expected.body = ChatMessageBody::Text { text: "accepted".into() };
	expected.edited_at = Some(5);
	assert_eq!(held(&window, "m1"), Some(expected));
}

#[test]
fn rejecting_overlapping_reactions_preserves_the_peer_count_and_an_intervening_edit() {
	let mut window = opened(&["m1"], None);
	let (_, original) = window.begin_reaction("m1", "⭐".into()).unwrap();
	window.accept(original);
	let (_, first) = window.begin_reaction("m1", "👍".into()).unwrap();
	let (_, last) = window.begin_reaction("m1", "🎉".into()).unwrap();
	window.apply(ChatFeedUpdate::ReactionPlaced {
		message_id: "m1".into(),
		participant_id: "peer".into(),
		emoji: "🎉".into(),
	});
	let (_, edit) = window.begin_edit("m1", "draft".into(), 7).unwrap();
	let mut expected = contact("m1");
	expected.body = ChatMessageBody::Text { text: "product".into() };
	expected.edited_at = Some(8);
	window.apply(ChatFeedUpdate::Edited {
		message_id: "m1".into(),
		body: expected.body.clone(),
		edited_at: 8,
	});
	window.undo(first);
	window.undo(last);
	window.undo(edit);
	expected.reactions = vec![
		ChatReactionSummary { emoji: "⭐".into(), count: 1, reacted_by_user: true, unseen: false },
		ChatReactionSummary {
			emoji: "🎉".into(), count: 1, reacted_by_user: false, unseen: true
		},
	];
	assert_eq!(held(&window, "m1"), Some(expected));
}

#[test]
fn a_deleted_message_drops_its_pending_changes_even_if_the_id_is_reused() {
	let mut window = opened(&["m1"], None);
	let (_, edit) = window.begin_edit("m1", "draft".into(), 9).unwrap();
	let (_, reaction) = window.begin_reaction("m1", "👍".into()).unwrap();
	window.remove("m1");
	let replacement = message("m1", "peer", ChatMessageStatus::Read);
	window.insert_live(replacement.clone());
	window.accept(edit);
	window.undo(reaction);
	assert_eq!(held(&window, "m1"), Some(replacement));
}

// The host tells the product only news: a newer message the user saw, or a
// message or reaction the product still gives as unseen.
#[test]
fn the_user_seeing_messages_tells_the_product_only_news() {
	let mut window = opened(&["m1", "m2", "m3"], None);
	let mark = window.mark_seen(&["m1".into(), "m2".into()]).expect("m2 is unread");
	assert_eq!(mark, SeenMark { message_id: "m2".into(), timestamp: 2 });
	let unread: Vec<bool> = window.messages().iter().map(|shown| shown.unread).collect();
	assert_eq!(unread, [false, false, true]);

	window.seen_reported(mark.clone());
	window.apply(ChatFeedUpdate::StatusChanged {
		message_id: "m1".into(),
		status: ChatMessageStatus::Read,
	});
	window.apply(ChatFeedUpdate::StatusChanged {
		message_id: "m2".into(),
		status: ChatMessageStatus::Read,
	});
	assert_eq!(window.mark_seen(&["m1".into()]), None, "m1 is older and read");
	assert_eq!(window.mark_seen(&["m2".into()]), None, "m2 was told already");
	assert_eq!(
		window.mark_seen(&["m3".into()]),
		Some(SeenMark { message_id: "m3".into(), timestamp: 3 })
	);
	assert_eq!(window.mark_seen(&["m9".into()]), None, "the window does not hold m9");
}

// The cache holds what the screen showed of the newest messages, and a
// restored window shows it while it waits for the product.
#[test]
fn a_closed_room_keeps_its_newest_page_to_show_at_the_next_open() {
	let mut scrolled = opened(&["m5", "m6"], Some("c4"));
	assert!(scrolled.cache_entry().is_some());
	scrolled.take_older_page(before("c4"), page(&["m3", "m4"], Some("c2")));
	scrolled.take_older_page(before("c2"), page(&["m1", "m2"], None));
	assert_eq!(scrolled.cache_entry(), None, "the window no longer shows the newest page");

	let mut window = opened(&["m1", "m2"], None);
	window.insert_live(contact("m3"));
	let mark = window.mark_seen(&["m3".into()]).expect("m3 is unread");
	window.seen_reported(mark.clone());
	let entry = window.cache_entry().expect("the window shows the newest page");
	assert_eq!(
		entry,
		WindowCacheEntry {
			messages: vec![contact("m2"), contact("m3")],
			seen: Some(mark.clone()),
			reported_seen: Some(mark),
		}
	);

	let restored = ProductRoomWindow::restored(SMALL, entry);
	assert_eq!(ids(&restored), ["m2", "m3"]);
	assert!(restored.messages().iter().all(|shown| !shown.unread));
	assert_eq!(restored.older_anchor(), None, "older pages wait for the newest page");
	assert_eq!(restored.cache_entry(), None);
}

/// The message `window` shows under `message_id`.
fn held(window: &ProductRoomWindow, message_id: &str) -> Option<ChatMessage> {
	window
		.messages()
		.into_iter()
		.find(|shown| shown.message.message_id == message_id)
		.map(|shown| shown.message)
}
