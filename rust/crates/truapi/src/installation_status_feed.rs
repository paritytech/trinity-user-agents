//! The status a host reports for its installation.

use std::sync::Mutex;

use futures::{
	StreamExt,
	channel::mpsc,
	stream::{self, BoxStream},
};

use crate::installation::InstallationStatus;

/// Holds the status the host reported last and passes every change on.
pub struct InstallationStatusFeed(Mutex<FeedState>);

struct FeedState {
	current: InstallationStatus,
	subscribers: Vec<mpsc::UnboundedSender<InstallationStatus>>,
}

impl InstallationStatusFeed {
	/// A feed whose current status is `initial`.
	pub fn new(initial: InstallationStatus) -> Self {
		Self(Mutex::new(FeedState { current: initial, subscribers: Vec::new() }))
	}

	/// The status reported last.
	pub fn current(&self) -> InstallationStatus {
		self.0.lock().expect("installation status mutex poisoned").current.clone()
	}

	/// The current status first, then every change of it, none of them skipped
	/// for a slow reader.
	pub fn subscribe(&self) -> BoxStream<'static, InstallationStatus> {
		let (sender, changes) = mpsc::unbounded();
		let mut state = self.0.lock().expect("installation status mutex poisoned");
		state.subscribers.retain(|subscriber| !subscriber.is_closed());
		state.subscribers.push(sender);
		let current = state.current.clone();
		stream::once(core::future::ready(current)).chain(changes).boxed()
	}

	/// Makes `status` the current one and passes it on, unless it already is.
	pub fn report(&self, status: InstallationStatus) {
		let mut state = self.0.lock().expect("installation status mutex poisoned");
		if state.current == status {
			return;
		}
		state.current = status.clone();
		state
			.subscribers
			.retain(|subscriber| subscriber.unbounded_send(status.clone()).is_ok());
	}
}

#[cfg(test)]
mod tests;
