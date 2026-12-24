//! [`WaitTagSignals`]: delivers each fired wait tag to the workers of its
//! domain.

use std::collections::HashMap;

use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use parking_lot::Mutex;

use super::{model::DomainId, policy::PendingSubmissionWaitTag};

/// The listeners of fired wait tags, by domain.
///
/// Held in memory only. A tag fired while no worker of its domain runs is
/// dropped, which loses nothing: a new worker asks about every waiting
/// transaction at once.
#[derive(Default)]
pub struct WaitTagSignals {
	listeners: Mutex<HashMap<DomainId, Vec<UnboundedSender<PendingSubmissionWaitTag>>>>,
}

impl WaitTagSignals {
	/// Every tag fired for `domain` from now on, in order. Tags queue rather
	/// than collapse, because each one wakes different transactions.
	pub fn subscribe(&self, domain: DomainId) -> UnboundedReceiver<PendingSubmissionWaitTag> {
		let (sender, receiver) = mpsc::unbounded();
		let mut listeners = self.listeners.lock();
		let domain_listeners = listeners.entry(domain).or_default();
		domain_listeners.retain(|listener| !listener.is_closed());
		domain_listeners.push(sender);
		receiver
	}

	/// Sends `tag` to every listener of `domain`.
	pub fn fire(&self, domain: &DomainId, tag: &PendingSubmissionWaitTag) {
		let mut listeners = self.listeners.lock();
		let Some(domain_listeners) = listeners.get_mut(domain) else {
			return;
		};
		domain_listeners.retain(|listener| !listener.is_closed());
		for listener in domain_listeners.iter() {
			// A listener that closed since belongs to a stopped worker, and
			// a new worker asks afresh.
			let _ = listener.unbounded_send(tag.clone());
		}
	}
}

#[cfg(test)]
mod tests;
