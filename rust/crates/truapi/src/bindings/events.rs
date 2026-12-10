use futures::{
	channel::mpsc,
	stream::{self, BoxStream, StreamExt},
};
use std::{collections::HashMap, sync::Mutex};
use truapi::{ProductId, latest};

use super::subscribers::Subscribers;

/// Fans host notifications out to the product subscriptions and chain
/// connections that wait on them.
#[derive(Default)]
pub struct NativeEventBus {
	theme_changes:
		Mutex<Subscribers<(), Result<latest::HostThemeSubscribeItem, latest::GenericError>>>,
	locale_changes:
		Mutex<Subscribers<(), Result<latest::HostLocaleSubscribeItem, latest::GenericError>>>,
	preimage_changes: Mutex<Subscribers<Vec<u8>, Option<Vec<u8>>>>,
	storage_changes: Mutex<
		Subscribers<String, Result<latest::HostLocalStorageChangeItem, latest::GenericError>>,
	>,
	chain_events: Mutex<NativeChainEvents>,
	chat_room_changes: Mutex<Subscribers<ProductId, latest::HostChatListSubscribeItem>>,
}

#[derive(Default)]
struct NativeChainEvents {
	responses: HashMap<u32, mpsc::UnboundedSender<String>>,
	early_close_generation: u64,
}

impl NativeEventBus {
	/// Stream the theme: `current` first, then every host change.
	pub fn subscribe_theme(
		&self,
		current: Result<latest::HostThemeSubscribeItem, latest::GenericError>,
	) -> BoxStream<'static, Result<latest::HostThemeSubscribeItem, latest::GenericError>> {
		let (tx, rx) = mpsc::unbounded();
		self.theme_changes
			.lock()
			.expect("native theme subscribers mutex poisoned")
			.register((), tx);
		stream::once(async move { current }).chain(rx).boxed()
	}

	/// Deliver a host theme change to every live theme subscriber.
	pub fn notify_theme_changed(&self, theme: latest::HostThemeSubscribeItem) {
		self.theme_changes
			.lock()
			.expect("native theme subscribers mutex poisoned")
			.send(&(), &Ok(theme));
	}

	/// Deliver a host theme read failure to every live theme subscriber.
	///
	/// The failure retains the same stream error shape as the initial snapshot.
	pub fn notify_theme_error(&self, error: latest::GenericError) {
		self.theme_changes
			.lock()
			.expect("native theme subscribers mutex poisoned")
			.send(&(), &Err(error));
	}

	/// Stream the locale: `current` first, then every host change.
	pub fn subscribe_locale(
		&self,
		current: Result<latest::HostLocaleSubscribeItem, latest::GenericError>,
	) -> BoxStream<'static, Result<latest::HostLocaleSubscribeItem, latest::GenericError>> {
		let (tx, rx) = mpsc::unbounded();
		self.locale_changes
			.lock()
			.expect("native locale subscribers mutex poisoned")
			.register((), tx);
		stream::once(async move { current }).chain(rx).boxed()
	}

	/// Deliver a host locale change to every live locale subscriber.
	pub fn notify_locale_changed(&self, locale: latest::HostLocaleSubscribeItem) {
		self.locale_changes
			.lock()
			.expect("native locale subscribers mutex poisoned")
			.send(&(), &Ok(locale));
	}

	/// Deliver a host locale read failure to every live locale subscriber.
	///
	/// The failure retains the same stream error shape as the initial snapshot.
	pub fn notify_locale_error(&self, error: latest::GenericError) {
		self.locale_changes
			.lock()
			.expect("native locale subscribers mutex poisoned")
			.send(&(), &Err(error));
	}

	/// Stream later host changes to the preimage stored under `key`.
	pub fn subscribe_preimage_changes(
		&self,
		key: Vec<u8>,
	) -> mpsc::UnboundedReceiver<Option<Vec<u8>>> {
		let (tx, rx) = mpsc::unbounded();
		self.preimage_changes
			.lock()
			.expect("native preimage subscribers mutex poisoned")
			.register(key, tx);
		rx
	}

	/// Deliver a preimage change to the subscribers of `key`.
	pub fn notify_preimage_changed(&self, key: &[u8], value: Option<Vec<u8>>) {
		self.preimage_changes
			.lock()
			.expect("native preimage subscribers mutex poisoned")
			.send(key, &value);
	}

	/// Stream later changes to the product storage value under `key`.
	pub fn subscribe_storage_changes(
		&self,
		key: String,
	) -> mpsc::UnboundedReceiver<Result<latest::HostLocalStorageChangeItem, latest::GenericError>>
	{
		let (tx, rx) = mpsc::unbounded();
		self.storage_changes
			.lock()
			.expect("native storage subscribers mutex poisoned")
			.register(key, tx);
		rx
	}

	/// Deliver a product storage change to the subscribers of `key`.
	pub fn notify_storage_changed(&self, key: &str, value: Option<Vec<u8>>) {
		let item = latest::HostLocalStorageChangeItem { value };
		self.storage_changes
			.lock()
			.expect("native storage subscribers mutex poisoned")
			.send(key, &Ok(item));
	}

	/// Deliver `None` to the subscribers of every product storage key that
	/// starts with `prefix`.
	pub fn notify_storage_cleared_under(&self, prefix: &str) {
		let item = latest::HostLocalStorageChangeItem { value: None };
		self.storage_changes
			.lock()
			.expect("native storage subscribers mutex poisoned")
			.send_matching(|key| key.starts_with(prefix), &Ok(item));
	}

	/// Count of host-reported closes, taken before a connect so a close that
	/// lands during it is not missed.
	pub fn chain_close_generation(&self) -> u64 {
		self.chain_events
			.lock()
			.expect("native chain subscribers mutex poisoned")
			.early_close_generation
	}

	/// Route responses for `connection_id` to a new receiver, or `None` when the
	/// host closed the connection after `close_generation` was read.
	pub fn register_chain(
		&self,
		connection_id: u32,
		close_generation: u64,
	) -> Option<mpsc::UnboundedReceiver<String>> {
		let mut events = self.chain_events.lock().expect("native chain subscribers mutex poisoned");
		if events.early_close_generation != close_generation {
			return None;
		}
		let (tx, rx) = mpsc::unbounded();
		events.responses.insert(connection_id, tx);
		Some(rx)
	}

	/// Deliver one JSON-RPC response to the connection it belongs to.
	pub fn notify_chain_response(&self, connection_id: u32, json: String) {
		let mut events = self.chain_events.lock().expect("native chain subscribers mutex poisoned");
		let Some(tx) = events.responses.get(&connection_id) else {
			return;
		};
		if tx.unbounded_send(json).is_err() {
			events.responses.remove(&connection_id);
		}
	}

	/// End the response stream of a connection the host closed.
	pub fn notify_chain_closed(&self, connection_id: u32) {
		if !self.close_chain_if_registered(connection_id) {
			// Native callbacks can close a connection before returning its ID.
			self.note_early_chain_close();
		}
	}

	/// End the response stream of `connection_id` and report whether this bus
	/// was the one holding it.
	///
	/// A product execution reports a close to its own bus and to the shared
	/// one, because either may hold the connection. Exactly one of them does,
	/// so a miss here is routine and must not be mistaken for a close that
	/// raced a connect: see [`Self::note_early_chain_close`].
	pub fn close_chain_if_registered(&self, connection_id: u32) -> bool {
		self.chain_events
			.lock()
			.expect("native chain subscribers mutex poisoned")
			.responses
			.remove(&connection_id)
			.is_some()
	}

	/// Record that the host closed a connection whose id no bus recognised,
	/// which is what a close arriving before `chain_connect` returns looks
	/// like. Invalidates connects that read the generation before it.
	pub fn note_early_chain_close(&self) {
		let mut events = self.chain_events.lock().expect("native chain subscribers mutex poisoned");
		events.early_close_generation = events.early_close_generation.wrapping_add(1);
	}

	/// Stop routing responses for a connection the core closed.
	pub fn unregister_chain(&self, connection_id: u32) {
		self.chain_events
			.lock()
			.expect("native chain subscribers mutex poisoned")
			.responses
			.remove(&connection_id);
	}

	/// Register for later room changes, separately from the snapshot: a mutex
	/// cannot be held across the host's await the way `subscribe_pocket_cards` does.
	pub fn chat_room_changes(
		&self,
		product_id: ProductId,
	) -> BoxStream<'static, latest::HostChatListSubscribeItem> {
		let (tx, rx) = mpsc::unbounded();
		self.chat_room_changes
			.lock()
			.expect("native Chat room subscribers mutex poisoned")
			.register(product_id, tx);
		rx.boxed()
	}

	/// Deliver a full room-list replacement to this product's live Chat subscribers.
	pub fn notify_chat_rooms_changed(&self, product_id: &ProductId, rooms: Vec<latest::ChatRoom>) {
		let item = latest::HostChatListSubscribeItem { rooms };
		self.chat_room_changes
			.lock()
			.expect("native Chat room subscribers mutex poisoned")
			.send(product_id, &item);
	}
}

#[cfg(test)]
mod tests;
