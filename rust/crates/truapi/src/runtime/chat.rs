//! Connection-scoped Chat streams shared by product and native entrypoints.

use std::{
	collections::HashSet,
	sync::{Arc, Mutex, MutexGuard},
};

use futures::{StreamExt, channel::oneshot, future, stream};
use truapi::{CallError, CancellationToken, Subscription, latest::HostChatActionSubscribeItem};

use super::ActionChannel;
use crate::{host_core::ProductRuntimeError, platform::ChatPlatform};

/// Chat is bound independently of the other surfaces sharing a worker.
pub struct ChatChannel {
	state: Mutex<State>,
}

struct State {
	binding: Binding,
	/// Subscriptions waiting for a binding. Dropping a sender wakes its waiter.
	waiting: Vec<oneshot::Sender<()>>,
	/// Connections whose subscriptions must not follow another binding.
	detached: HashSet<u64>,
}

enum Binding {
	#[cfg(not(target_arch = "wasm32"))]
	Disabled,
	Enabled(Option<Arc<ChatStreams>>),
	Closed,
}

/// What a subscription that follows the bindings does next.
enum Next {
	Follow(Arc<ChatStreams>),
	#[cfg(not(target_arch = "wasm32"))]
	Wait(oneshot::Receiver<()>),
	End,
}

impl ChatChannel {
	/// An adapter whose presence grants Chat access.
	pub fn enabled() -> Self {
		Self {
			state: Mutex::new(State {
				binding: Binding::Enabled(None),
				waiting: Vec::new(),
				detached: HashSet::new(),
			}),
		}
	}

	fn lock(&self) -> MutexGuard<'_, State> {
		self.state.lock().expect("chat binding poisoned")
	}

	/// A new binding never inherits an earlier binding's actions or subscribers.
	///
	/// Subscriptions that follow the bindings resume on the new binding.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn set_enabled(&self, enabled: bool) {
		let mut state = self.lock();
		if matches!(state.binding, Binding::Closed) ||
			matches!(state.binding, Binding::Enabled(_)) == enabled
		{
			return;
		}
		let next = if enabled { Binding::Enabled(None) } else { Binding::Disabled };
		let old = core::mem::replace(&mut state.binding, next);
		let waiting = core::mem::take(&mut state.waiting);
		drop(state);
		Self::revoke(old);
		drop(waiting);
	}

	/// End the current binding for good, discarding its buffered actions.
	pub fn close(&self) {
		let mut state = self.lock();
		let old = core::mem::replace(&mut state.binding, Binding::Closed);
		let waiting = core::mem::take(&mut state.waiting);
		drop(state);
		Self::revoke(old);
		drop(waiting);
	}

	/// Whether the execution closed this channel.
	pub fn is_closed(&self) -> bool {
		matches!(self.lock().binding, Binding::Closed)
	}

	fn revoke(binding: Binding) {
		if let Binding::Enabled(Some(streams)) = binding {
			streams.revoked.cancel();
			streams.actions.close();
		}
	}

	fn streams(&self, session: CancellationToken) -> Result<Arc<ChatStreams>, ProductRuntimeError> {
		let mut state = self.lock();
		let current = match &mut state.binding {
			Binding::Enabled(current) => current,
			#[cfg(not(target_arch = "wasm32"))]
			Binding::Disabled => return Err(ProductRuntimeError::Denied),
			Binding::Closed => return Err(ProductRuntimeError::Closed),
		};
		if session.is_cancelled() {
			return Err(ProductRuntimeError::Denied);
		}
		Ok(Self::current_streams(current, &session))
	}

	fn current_streams(
		current: &mut Option<Arc<ChatStreams>>,
		session: &CancellationToken,
	) -> Arc<ChatStreams> {
		if let Some(streams) = current &&
			!streams.session.is_cancelled()
		{
			return streams.clone();
		}
		let streams = Arc::new(ChatStreams {
			session: session.clone(),
			revoked: CancellationToken::default(),
			actions: ActionChannel::chat(),
			detached: Mutex::default(),
		});
		*current = Some(streams.clone());
		streams
	}

	fn step(&self, session: &CancellationToken, instance: u64) -> Next {
		let mut guard = self.lock();
		let state = &mut *guard;
		if session.is_cancelled() || state.detached.contains(&instance) {
			return Next::End;
		}
		match &mut state.binding {
			Binding::Enabled(current) => Next::Follow(Self::current_streams(current, session)),
			#[cfg(not(target_arch = "wasm32"))]
			Binding::Disabled => {
				let (wake, woken) = oneshot::channel();
				state.waiting.retain(|waiting| !waiting.is_canceled());
				state.waiting.push(wake);
				Next::Wait(woken)
			},
			Binding::Closed => Next::End,
		}
	}

	/// Follow the Chat surface from one binding to the next.
	///
	/// `open` runs once for each binding, at once when a surface is bound, so a
	/// later binding never replays what an earlier one buffered. Nothing is
	/// delivered while no surface is bound, and on a new binding the first
	/// subscription to open hears what the host published before it. The stream
	/// ends at logout, when the execution closes the channel, when the
	/// connection `instance` detaches, or with the first failure `open`'s stream
	/// reports while its binding is still current.
	pub fn follow<T, E>(
		self: &Arc<Self>,
		session: CancellationToken,
		instance: u64,
		open: impl FnMut(&ChatStreams) -> Subscription<T, CallError<E>> + Send + 'static,
	) -> Subscription<T, CallError<E>>
	where
		T: Send + 'static,
		E: Send + 'static,
	{
		let mut following = Following {
			channel: self.clone(),
			session,
			instance,
			open,
			current: None,
			waiting: None,
			ended: false,
		};
		following.advance();
		Subscription::new(stream::unfold(following, Following::next_item))
	}

	/// Drop the action subscribers of one transport connection.
	///
	/// Its subscriptions stop following later bindings too, so actions
	/// buffered for the next connection stay buffered.
	pub fn detach(&self, instance: u64) {
		let mut state = self.lock();
		state.detached.insert(instance);
		let waiting = core::mem::take(&mut state.waiting);
		if let Binding::Enabled(Some(streams)) = &state.binding {
			streams.detach(instance);
		}
		drop(state);
		drop(waiting);
	}
}

/// The streams belong to exactly one binding and one authenticated session.
pub struct ChatStreams {
	session: CancellationToken,
	revoked: CancellationToken,
	actions: ActionChannel<HostChatActionSubscribeItem>,
	/// Connections that went away. Checked with each subscribe, so one racing
	/// its detach never takes the actions buffered for the next connection.
	detached: Mutex<HashSet<u64>>,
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

	/// Listen to this generation's actions. A detached connection hears none.
	pub fn subscribe<E: Send + 'static>(
		&self,
		instance: u64,
	) -> Subscription<HostChatActionSubscribeItem, CallError<E>> {
		let detached = self.detached.lock().expect("chat detached connections poisoned");
		if detached.contains(&instance) {
			return Subscription::new(stream::empty());
		}
		let actions = self.actions.subscribe(instance);
		drop(detached);
		self.guard(actions)
	}

	fn detach(&self, instance: u64) {
		let mut detached = self.detached.lock().expect("chat detached connections poisoned");
		detached.insert(instance);
		self.actions.detach(instance);
	}
}

/// The binding a following subscription currently reads.
struct Followed<T, E> {
	streams: Arc<ChatStreams>,
	subscription: Subscription<T, CallError<E>>,
}

struct Following<T, E, F> {
	channel: Arc<ChatChannel>,
	session: CancellationToken,
	instance: u64,
	open: F,
	current: Option<Followed<T, E>>,
	/// Resolves when the binding changes while no surface is bound.
	waiting: Option<oneshot::Receiver<()>>,
	ended: bool,
}

impl<T, E, F> Following<T, E, F>
where
	F: FnMut(&ChatStreams) -> Subscription<T, CallError<E>>,
{
	fn advance(&mut self) {
		match self.channel.step(&self.session, self.instance) {
			Next::Follow(streams) => {
				let subscription = (self.open)(&streams);
				self.current = Some(Followed { streams, subscription });
			},
			#[cfg(not(target_arch = "wasm32"))]
			Next::Wait(woken) => self.waiting = Some(woken),
			Next::End => self.ended = true,
		}
	}

	async fn next_item(mut self) -> Option<(Result<T, CallError<E>>, Self)> {
		loop {
			if self.ended {
				return None;
			}
			if let Some(followed) = &mut self.current {
				let item = followed.subscription.next().await;
				let revoked = followed.streams.revoked.is_cancelled();
				if self.session.is_cancelled() {
					return None;
				}
				// A revoked binding's items, and the failure a subscribe racing
				// its revocation reports, are dropped for the next binding.
				if !revoked {
					let item = item?;
					self.ended = item.is_err();
					return Some((item, self));
				}
				self.current = None;
			}
			if let Some(woken) = self.waiting.take() {
				future::select(woken, self.session.cancelled()).await;
			}
			self.advance();
		}
	}
}

/// Platform and matching stream lifetime from a single access check.
pub struct ChatAccess<T = Arc<dyn ChatPlatform>> {
	/// What the host installed for Chat on this worker.
	pub platform: T,
	/// The current binding's streams.
	pub streams: Arc<ChatStreams>,
}

/// The session a Chat entry point runs in, with what the host installed for Chat.
///
/// Fails with `Denied` for an execution that is not a worker or has no active
/// session, and with `Unsupported` when the host installed nothing. It does not
/// read the binding: a subscription that follows the bindings opens without
/// one.
pub fn chat_session_for<T>(
	execution_kind: crate::platform::ExecutableKind,
	session: Option<CancellationToken>,
	capability: Option<T>,
) -> Result<(CancellationToken, T), ProductRuntimeError> {
	if execution_kind != crate::platform::ExecutableKind::Worker {
		return Err(ProductRuntimeError::Denied);
	}
	let session = session.ok_or(ProductRuntimeError::Denied)?;
	let platform = capability.ok_or(ProductRuntimeError::Unsupported)?;
	Ok((session, platform))
}

/// Chat access policy shared by the wire runtime and the native entrypoints.
///
/// Returns `capability`, which is what the host installed for Chat, with the
/// streams of the channel's current binding. Fails as [`chat_session_for`]
/// does, with `Denied` when no Chat surface is bound, and with `Closed` once
/// the execution closed the channel.
pub fn chat_access_for<T>(
	execution_kind: crate::platform::ExecutableKind,
	session: Option<CancellationToken>,
	capability: Option<T>,
	channel: &ChatChannel,
) -> Result<ChatAccess<T>, ProductRuntimeError> {
	let (session, platform) = chat_session_for(execution_kind, session, capability)?;
	Ok(ChatAccess { platform, streams: channel.streams(session)? })
}

#[cfg(test)]
mod tests;
