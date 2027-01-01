//! A [`Timer`] for tests whose waits end at once.

use core::time::Duration;
use std::sync::Arc;

use futures::future::BoxFuture;
use parking_lot::Mutex;

use super::Timer;

/// A clock whose waits end at once, recording how long each was.
///
/// Clones share the record, so a test can keep one while the code it runs
/// owns another.
#[derive(Clone, Default)]
pub struct RecordingTimer {
	waits: Arc<Mutex<Vec<Duration>>>,
}

impl RecordingTimer {
	/// The waits asked for so far, in order.
	pub fn waits(&self) -> Vec<Duration> {
		self.waits.lock().clone()
	}
}

impl Timer for RecordingTimer {
	fn sleep(&self, duration: Duration) -> BoxFuture<'static, ()> {
		self.waits.lock().push(duration);
		Box::pin(async {})
	}

	fn now(&self) -> Duration {
		Duration::ZERO
	}
}
