//! A [`Timer`] for tests whose waits never end.

use core::time::Duration;

use futures::future::BoxFuture;

use super::Timer;

/// A clock whose waits never end, so only a cancellation ends one.
pub struct PendingTimer;

impl Timer for PendingTimer {
	fn sleep(&self, _duration: Duration) -> BoxFuture<'static, ()> {
		Box::pin(core::future::pending())
	}

	fn now(&self) -> Duration {
		Duration::ZERO
	}
}
