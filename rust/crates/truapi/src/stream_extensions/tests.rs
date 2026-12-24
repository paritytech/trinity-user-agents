use futures::{FutureExt, executor::block_on};

use super::*;

/// A product is shown each status once, but every failed read, because a
/// failure says nothing about whether the status changed.
#[test]
fn repeated_values_pass_once_and_every_error_passes() {
	let items = stream::iter([Ok(1), Ok(1), Err("lost"), Err("lost"), Ok(1), Ok(2)]);

	let distinct: Vec<Result<u8, &str>> = block_on(items.distinct_until_changed().collect());

	assert_eq!(distinct, vec![Ok(1), Err("lost"), Err("lost"), Ok(2)]);
}

/// The stream ends with the item that marks the end, so a caller sees it.
#[test]
fn items_stop_after_the_first_last_one() {
	let items = stream::iter([1, 2, 3, 4]);

	let taken: Vec<u8> = block_on(items.take_until_inclusive(|item| *item == 2).collect());

	assert_eq!(taken, vec![1, 2]);
}

/// A replaced stream says nothing more, even when it had items left, and the
/// combined stream ends with the stream it follows rather than with `self`.
#[test]
fn only_the_latest_stream_is_followed_until_it_ends() {
	let (replace, replacements) = futures::channel::mpsc::unbounded::<BoxStream<'static, u8>>();
	let (first_items, first) = futures::channel::mpsc::unbounded::<u8>();
	let (second_items, second) = futures::channel::mpsc::unbounded::<u8>();
	let mut followed = replacements.switch_latest();

	replace.unbounded_send(first.boxed()).expect("receiver alive");
	first_items.unbounded_send(1).expect("receiver alive");
	assert_eq!(block_on(followed.next()), Some(1));

	replace.unbounded_send(second.boxed()).expect("receiver alive");
	second_items.unbounded_send(2).expect("receiver alive");
	assert_eq!(block_on(followed.next()), Some(2));
	assert!(
		first_items.unbounded_send(3).is_err(),
		"the replaced stream is dropped, so nothing it yields can reach the follower"
	);

	drop(replace);
	second_items.unbounded_send(4).expect("receiver alive");
	assert_eq!(block_on(followed.next()), Some(4), "the followed stream outlives `self`");
	drop(second_items);
	assert_eq!(block_on(followed.next()), None);
}

/// With nothing to follow, the end of `self` is the end.
#[test]
fn a_stream_of_no_streams_ends() {
	let streams = stream::empty::<BoxStream<'static, u8>>();

	let items: Vec<u8> = block_on(streams.switch_latest().collect());

	assert_eq!(items, Vec::<u8>::new());
}

/// A caller that needs two values at once must not act before it knows both,
/// and then needs the latest of each.
#[test]
fn a_change_of_either_stream_yields_the_latest_pair() {
	let (left_items, left) = futures::channel::mpsc::unbounded::<u8>();
	let (right_items, right) = futures::channel::mpsc::unbounded::<&str>();
	let mut pairs = left.combine_latest(right);

	left_items.unbounded_send(1).expect("receiver alive");
	assert_eq!(pairs.next().now_or_never(), None, "the other stream yielded nothing yet");
	right_items.unbounded_send("a").expect("receiver alive");
	assert_eq!(block_on(pairs.next()), Some((1, "a")));
	left_items.unbounded_send(2).expect("receiver alive");
	assert_eq!(block_on(pairs.next()), Some((2, "a")));

	drop(left_items);
	right_items.unbounded_send("b").expect("receiver alive");
	assert_eq!(block_on(pairs.next()), Some((2, "b")), "an ended stream keeps its last item");
	drop(right_items);
	assert_eq!(block_on(pairs.next()), None);
}
