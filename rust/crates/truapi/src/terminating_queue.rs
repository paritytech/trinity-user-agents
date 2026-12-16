//! A bounded queue between producers that cannot wait and one stream that
//! reads them. It ends at its first failure, so a reader never goes on past a
//! lost item.

use core::{
	pin::Pin,
	task::{Context, Poll},
};
use std::{
	collections::VecDeque,
	sync::{Arc, Mutex, MutexGuard},
};

use futures::{Stream, task::AtomicWaker};

/// The message every host reports a full queue of media events with. JavaScript
/// hosts match on it.
pub const MEDIA_EVENT_OVERFLOW: &str = "media event overflow";
/// Most events a media backend can have waiting for the core.
pub const MEDIA_BACKEND_EVENT_CAPACITY: usize = 128;

/// Why [`TerminatingQueue::push`] took no item.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum PushError {
	/// The queue had already ended, or its reader was gone.
	Closed,
	/// The queue was full, which ended it.
	Overflow,
}

/// The producer side. Its stream comes from [`TerminatingQueue::read`].
pub struct TerminatingQueue<T, E> {
	state: Mutex<State<T, E>>,
	reader: AtomicWaker,
	capacity: usize,
	overflow: E,
}

struct State<T, E> {
	items: VecDeque<T>,
	error: Option<E>,
	closed: bool,
}

impl<T, E: Clone> TerminatingQueue<T, E> {
	/// A queue that holds `capacity` items and fails with `overflow` on one
	/// more.
	pub fn new(capacity: usize, overflow: E) -> Self {
		Self {
			state: Mutex::new(State { items: VecDeque::new(), error: None, closed: false }),
			reader: AtomicWaker::new(),
			capacity,
			overflow,
		}
	}

	/// Adds `item` for the reader, or ends the queue when it is full.
	pub fn push(&self, item: T) -> Result<(), PushError> {
		{
			let mut state = self.lock();
			if state.closed {
				return Err(PushError::Closed);
			}
			if state.items.len() < self.capacity {
				state.items.push_back(item);
				drop(state);
				self.reader.wake();
				return Ok(());
			}
		}
		self.fail(self.overflow.clone());
		Err(PushError::Overflow)
	}
}

impl<T, E> TerminatingQueue<T, E> {
	/// Ends the queue with `error`, dropping the items still waiting. Does
	/// nothing once it has ended.
	pub fn fail(&self, error: E) {
		{
			let mut state = self.lock();
			if state.closed {
				return;
			}
			state.items.clear();
			state.error = Some(error);
			state.closed = true;
		}
		self.reader.wake();
	}

	/// Ends the queue once the reader has taken the items still waiting.
	pub fn finish(&self) {
		self.lock().closed = true;
		self.reader.wake();
	}

	/// Whether the queue takes no more items.
	pub fn is_closed(&self) -> bool {
		self.lock().closed
	}

	/// The stream of the queue, for its only reader. `release` runs once, when
	/// the stream has failed or is dropped.
	pub fn read(self: &Arc<Self>, release: impl FnOnce() + Send + 'static) -> QueueStream<T, E> {
		QueueStream { queue: self.clone(), release: Some(Box::new(release)) }
	}

	fn lock(&self) -> MutexGuard<'_, State<T, E>> {
		self.state.lock().expect("terminating queue poisoned")
	}
}

/// The reader side of a [`TerminatingQueue`]. Dropping it closes the queue.
pub struct QueueStream<T, E> {
	queue: Arc<TerminatingQueue<T, E>>,
	release: Option<Box<dyn FnOnce() + Send>>,
}

impl<T, E> QueueStream<T, E> {
	fn close(&mut self) {
		// Runs in `Drop`, which must not panic on a poisoned lock.
		if let Ok(mut state) = self.queue.state.lock() {
			state.closed = true;
			state.items.clear();
		}
		if let Some(release) = self.release.take() {
			release();
		}
	}
}

impl<T, E> Stream for QueueStream<T, E> {
	type Item = Result<T, E>;

	fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
		self.queue.reader.register(cx.waker());
		let error = {
			let mut state = self.queue.lock();
			match (state.error.take(), state.items.pop_front()) {
				(Some(error), _) => error,
				(None, Some(item)) => return Poll::Ready(Some(Ok(item))),
				(None, None) if state.closed => return Poll::Ready(None),
				(None, None) => return Poll::Pending,
			}
		};
		self.close();
		Poll::Ready(Some(Err(error)))
	}
}

impl<T, E> Drop for QueueStream<T, E> {
	fn drop(&mut self) {
		self.close();
	}
}

#[cfg(test)]
mod tests;
