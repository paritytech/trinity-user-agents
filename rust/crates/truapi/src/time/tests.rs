use core::{future::poll_fn, task::Poll};
use std::sync::atomic::{AtomicUsize, Ordering};

use futures::executor::block_on;

use super::*;

/// A step of the DUB check before a claim whose share of the deadline is
/// spent must not start: it would send the host a call the core drops at
/// once. Any time left, however little, lets a step that answers at once
/// finish.
#[test]
fn a_zero_limit_never_polls_the_future() {
	let timer = ManualTimer::default();
	let polls = AtomicUsize::new(0);
	let answers_at_once = || {
		poll_fn(|_| {
			polls.fetch_add(1, Ordering::SeqCst);
			Poll::Ready(())
		})
	};

	let outcomes = [Duration::ZERO, Duration::from_nanos(1)]
		.map(|limit| block_on(within_on(&timer, limit, answers_at_once())));

	assert_eq!((outcomes, polls.load(Ordering::SeqCst)), ([None, Some(())], 1));
}
