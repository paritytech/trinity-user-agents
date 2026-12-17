//! Connection-scoped Chat streams shared by product and native entrypoints.

use std::sync::{Arc, Mutex};

use futures::{StreamExt, future};
use truapi::{CallError, CancellationToken, Subscription, latest::HostChatActionSubscribeItem};

use super::ActionChannel;
use crate::{host_core::ProductRuntimeError, platform::ChatPlatform};

/// Chat is bound independently of the other surfaces sharing a worker.
pub struct ChatChannel {
	state: Mutex<Binding>,
}

enum Binding {
	#[cfg(not(target_arch = "wasm32"))]
	Disabled,
	Enabled(Option<Arc<ChatStreams>>),
}

impl ChatChannel {
	/// An adapter whose presence grants Chat access.
	pub fn enabled() -> Self {
		Self { state: Mutex::new(Binding::Enabled(None)) }
	}

	/// A shared worker that must wait for its Chat surface to bind.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn unbound() -> Self {
		Self { state: Mutex::new(Binding::Disabled) }
	}

	/// A new binding never inherits an earlier binding's actions or subscribers.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn set_enabled(&self, enabled: bool) {
		let mut state = self.state.lock().expect("chat binding poisoned");
		if matches!(*state, Binding::Enabled(_)) == enabled {
			return;
		}
		let next = if enabled { Binding::Enabled(None) } else { Binding::Disabled };
		let old = core::mem::replace(&mut *state, next);
		drop(state);
		if let Binding::Enabled(Some(streams)) = old {
			streams.revoked.cancel();
			streams.actions.close();
		}
	}

	fn streams(&self, session: CancellationToken) -> Result<Arc<ChatStreams>, ProductRuntimeError> {
		let mut state = self.state.lock().expect("chat binding poisoned");
		let current = match &mut *state {
			Binding::Enabled(current) => current,
			#[cfg(not(target_arch = "wasm32"))]
			Binding::Disabled => return Err(ProductRuntimeError::Denied),
		};
		if session.is_cancelled() {
			return Err(ProductRuntimeError::Denied);
		}
		if let Some(streams) = current &&
			!streams.session.is_cancelled()
		{
			return Ok(streams.clone());
		}
		let streams = Arc::new(ChatStreams {
			session,
			revoked: CancellationToken::default(),
			actions: ActionChannel::chat(),
		});
		*current = Some(streams.clone());
		Ok(streams)
	}

	/// Drop the action subscribers of one transport connection.
	pub fn detach(&self, instance: u64) {
		if let Binding::Enabled(Some(streams)) = &*self.state.lock().expect("chat binding poisoned")
		{
			streams.actions.detach(instance);
		}
	}
}

/// The streams belong to exactly one binding and one authenticated session.
pub struct ChatStreams {
	session: CancellationToken,
	revoked: CancellationToken,
	actions: ActionChannel<HostChatActionSubscribeItem>,
}

impl ChatStreams {
	/// Stop even an idle subscription when either owner goes away.
	pub fn guard<T: Send + 'static, E: Send + 'static>(
		&self,
		stream: Subscription<T, E>,
	) -> Subscription<T, E> {
		Subscription::new(
			stream.take_until(future::select(self.revoked.cancelled(), self.session.cancelled())),
		)
	}

	/// Publish to this generation only, including when the worker has not subscribed yet.
	pub fn publish(&self, action: HostChatActionSubscribeItem) -> Result<(), ProductRuntimeError> {
		if self.session.is_cancelled() || self.revoked.is_cancelled() {
			return Err(ProductRuntimeError::Denied);
		}
		self.actions.publish(action)
	}

	/// Listen to this generation's actions.
	pub fn subscribe<E: Send + 'static>(
		&self,
		instance: u64,
	) -> Subscription<HostChatActionSubscribeItem, CallError<E>> {
		self.guard(self.actions.subscribe(instance))
	}
}

/// Platform and matching stream lifetime from a single access check.
pub struct ChatAccess {
	/// The host adapter for this worker.
	pub platform: Arc<dyn ChatPlatform>,
	/// The current binding's streams.
	pub streams: Arc<ChatStreams>,
}

/// Chat access policy shared by the wire runtime and the native entrypoints:
/// only a Chat-kind execution with an active session may use Chat, and the
/// host must have installed a native adapter.
pub fn chat_platform_for(
	execution_kind: crate::platform::ExecutableKind,
	session: Option<CancellationToken>,
	chat: Option<&Arc<dyn ChatPlatform>>,
	channel: &ChatChannel,
) -> Result<ChatAccess, ProductRuntimeError> {
	if execution_kind != crate::platform::ExecutableKind::Worker {
		return Err(ProductRuntimeError::Denied);
	}
	let session = session.ok_or(ProductRuntimeError::Denied)?;
	let platform = chat.cloned().ok_or(ProductRuntimeError::Unsupported)?;
	Ok(ChatAccess { platform, streams: channel.streams(session)? })
}

#[cfg(test)]
mod tests;
