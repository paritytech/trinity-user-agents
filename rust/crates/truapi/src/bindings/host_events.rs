use std::sync::Arc;

use truapi::latest;

use super::{errors::HostRejection, events::NativeEventBus};

/// Host notifications shared by every execution of one runtime.
///
/// Create this before the runtime so callbacks can report connection and storage changes during
/// startup.
#[derive(uniffi::Object)]
pub struct HostEvents {
	/// Shared notification routing for this host and its executions.
	pub bus: Arc<NativeEventBus>,
}

#[uniffi::export]
impl HostEvents {
	/// Create an independent host event stream.
	#[uniffi::constructor]
	pub fn new() -> Arc<Self> {
		Arc::new(Self { bus: Arc::new(NativeEventBus::default()) })
	}

	/// Deliver the host's current theme to active subscribers.
	pub fn notify_theme_changed(&self, theme: latest::HostThemeSubscribeItem) {
		self.bus.notify_theme_changed(theme);
	}

	/// Deliver a theme failure to active subscribers.
	///
	/// The host also retains it as the snapshot used by future subscribers.
	pub fn notify_theme_error(&self, error: HostRejection) {
		self.bus.notify_theme_error(error.into());
	}

	/// Deliver the host's current locale to active subscribers.
	pub fn notify_locale_changed(&self, locale: latest::HostLocaleSubscribeItem) {
		self.bus.notify_locale_changed(locale);
	}

	/// Deliver a locale failure to active subscribers.
	///
	/// The host also retains it as the snapshot used by future subscribers.
	pub fn notify_locale_error(&self, error: HostRejection) {
		self.bus.notify_locale_error(error.into());
	}

	/// Deliver a preimage update, or its removal.
	pub fn notify_preimage_changed(&self, key: Vec<u8>, value: Option<Vec<u8>>) {
		self.bus.notify_preimage_changed(&key, value);
	}

	/// Deliver a product storage update under its opaque backing key.
	pub fn notify_storage_changed(&self, key: String, value: Option<Vec<u8>>) {
		self.bus.notify_storage_changed(&key, value);
	}

	/// Deliver a JSON-RPC response for an open connection.
	pub fn notify_chain_response(&self, connection_id: u32, json: String) {
		self.bus.notify_chain_response(connection_id, json);
	}

	/// End the response stream when the host closes a connection.
	pub fn notify_chain_closed(&self, connection_id: u32) {
		self.bus.notify_chain_closed(connection_id);
	}

	/// Deliver a complete replacement for the host's chat room list.
	pub fn notify_chat_rooms_changed(
		&self,
		product_id: crate::ProductId,
		rooms: Vec<latest::ChatRoom>,
	) {
		self.bus.notify_chat_rooms_changed(&product_id, rooms);
	}
}
