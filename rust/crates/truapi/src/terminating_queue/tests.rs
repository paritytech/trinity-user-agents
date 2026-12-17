use std::sync::atomic::{AtomicUsize, Ordering};

use futures::{FutureExt, StreamExt, executor::block_on};

use super::*;

#[test]
fn an_overflow_ends_the_stream_with_one_error_and_releases_the_producer_once() {
	let queue = Arc::new(TerminatingQueue::new(2, "overflow"));
	let released = Arc::new(AtomicUsize::new(0));
	let stream = queue.read({
		let released = released.clone();
		move || {
			released.fetch_add(1, Ordering::SeqCst);
		}
	});

	assert_eq!(
		[queue.push(1), queue.push(2), queue.push(3), queue.push(4)],
		[Ok(()), Ok(()), Err(PushError::Overflow), Err(PushError::Closed)]
	);

	assert_eq!(block_on(stream.collect::<Vec<_>>()), [Err("overflow")]);
	assert_eq!(released.load(Ordering::SeqCst), 1);
}

#[test]
fn a_finished_queue_still_delivers_what_was_waiting() {
	let queue = Arc::new(TerminatingQueue::new(2, "overflow"));
	let stream = queue.read(|| ());
	assert_eq!(queue.push(1), Ok(()));

	queue.finish();
	queue.fail("too late");

	assert_eq!(queue.push(2), Err(PushError::Closed));
	assert_eq!(block_on(stream.collect::<Vec<_>>()), [Ok(1)]);
}

#[test]
fn dropping_the_stream_closes_the_queue() {
	let queue = Arc::new(TerminatingQueue::new(2, "overflow"));
	let mut stream = queue.read(|| ());
	assert_eq!(stream.next().now_or_never(), None);

	drop(stream);

	assert_eq!(queue.push(1), Err(PushError::Closed));
}
