//! A value the host reports to the core, for the core to read and follow.

use std::sync::Mutex;

use futures::{
	StreamExt,
	channel::mpsc,
	stream::{self, BoxStream},
};

/// Holds the value the host reported last and tells subscribers about every
/// change. It lets the core subscribe to state the host owns, because a
/// stream cannot cross the native boundary.
pub struct ReportedValue<Value>(Mutex<ReportedState<Value>>);

struct ReportedState<Value> {
	current: Value,
	subscribers: Vec<mpsc::UnboundedSender<Value>>,
}

impl<Value: Clone + PartialEq + Send + 'static> ReportedValue<Value> {
	/// Starts with `initial` as the current value.
	pub fn new(initial: Value) -> Self {
		Self(Mutex::new(ReportedState { current: initial, subscribers: Vec::new() }))
	}

	/// The value reported last.
	pub fn current(&self) -> Value {
		self.0.lock().expect("reported value mutex poisoned").current.clone()
	}

	/// The current value first, then every change. A slow reader still gets
	/// every change.
	pub fn subscribe(&self) -> BoxStream<'static, Value> {
		let (sender, changes) = mpsc::unbounded();
		let mut state = self.0.lock().expect("reported value mutex poisoned");
		state.subscribers.retain(|subscriber| !subscriber.is_closed());
		state.subscribers.push(sender);
		let current = state.current.clone();
		stream::once(core::future::ready(current)).chain(changes).boxed()
	}

	/// Makes `value` the current one and sends it to the subscribers. Does
	/// nothing when `value` is already the current one.
	pub fn report(&self, value: Value) {
		let mut state = self.0.lock().expect("reported value mutex poisoned");
		if state.current == value {
			return;
		}
		state.current = value.clone();
		state
			.subscribers
			.retain(|subscriber| subscriber.unbounded_send(value.clone()).is_ok());
	}
}

#[cfg(test)]
mod tests;
