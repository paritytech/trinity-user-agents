//! The open screens of product rooms, and the pages kept of closed ones.

use std::sync::{Arc, Mutex, OnceLock};

use futures::channel::mpsc;
use truapi::{CancellationToken, latest::ChatFeedUpdate};

use super::{
	CACHED_PRODUCT_ROOMS, ProductRoomCache, ProductRoomKey, ProductRoomLink, WindowCacheEntry,
	WindowLimits,
};

/// What happened to a product room with an open screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProductRoomEvent {
	/// The product changed the messages of the room.
	Feed(Box<ChatFeedUpdate>),
	/// The room changed its configuration or is gone: what the screen shows
	/// may belong to another store of messages.
	Reset,
}

/// The product rooms of one chat store that keep their messages in the
/// product: who shows them, and the newest page of the closed ones.
pub struct ProductRoomHub {
	retired: CancellationToken,
	link: OnceLock<Arc<dyn ProductRoomLink>>,
	cache: Mutex<ProductRoomCache>,
	screens: Mutex<Vec<OpenScreen>>,
}

struct OpenScreen {
	key: ProductRoomKey,
	events: mpsc::UnboundedSender<ProductRoomEvent>,
	watch: Watch,
}

enum Watch {
	Window,
	Reset,
}

impl Default for ProductRoomHub {
	fn default() -> Self {
		Self {
			retired: CancellationToken::default(),
			link: OnceLock::new(),
			cache: Mutex::new(ProductRoomCache::new(CACHED_PRODUCT_ROOMS)),
			screens: Mutex::new(Vec::new()),
		}
	}
}

impl ProductRoomHub {
	/// The in-memory rooms served by one runtime.
	pub fn new(link: Arc<dyn ProductRoomLink>) -> Self {
		Self { link: OnceLock::from(link), ..Self::default() }
	}

	/// Cancels pending queries and closes screens when this owner leaves.
	pub fn retired(&self) -> &CancellationToken {
		&self.retired
	}

	/// Reach the products through `link` from now on. Set-once; answers
	/// whether this call installed it.
	pub fn install_link(&self, link: Arc<dyn ProductRoomLink>) -> bool {
		self.link.set(link).is_ok()
	}

	/// The link to the products, once the runtime installed it.
	pub fn link(&self) -> Option<Arc<dyn ProductRoomLink>> {
		if self.retired.is_cancelled() {
			return None;
		}
		self.link.get().cloned()
	}

	/// The events of `key` for one open screen, until the receiver is
	/// dropped.
	pub fn open(&self, key: ProductRoomKey) -> mpsc::UnboundedReceiver<ProductRoomEvent> {
		self.watch(key, Watch::Window)
	}

	/// Watch for a room reset without claiming feed events from the cache.
	///
	/// A new room with the same id can reuse the deleted room's generation.
	pub fn watch_reset(&self, key: ProductRoomKey) -> mpsc::UnboundedReceiver<ProductRoomEvent> {
		self.watch(key, Watch::Reset)
	}

	fn watch(
		&self,
		key: ProductRoomKey,
		watch: Watch,
	) -> mpsc::UnboundedReceiver<ProductRoomEvent> {
		let (events, receiver) = mpsc::unbounded();
		let mut screens = self.lock_screens();
		screens.retain(|screen| !screen.events.is_closed());
		screens.push(OpenScreen { key, events, watch });
		receiver
	}

	/// The product changed the messages of `key`. Its open screens change
	/// their windows; with none open, the page kept for the room changes.
	pub fn publish_feed(&self, key: &ProductRoomKey, update: ChatFeedUpdate) {
		let shown = self.send(key, &ProductRoomEvent::Feed(Box::new(update.clone())));
		if !shown {
			self.lock_cache().apply(key, update, WindowLimits::SCREEN);
		}
	}

	/// `key` changed its configuration or is gone: the page kept for it goes,
	/// and its open screens start again.
	pub fn reset(&self, key: &ProductRoomKey) {
		self.lock_cache().remove(key);
		self.send(key, &ProductRoomEvent::Reset);
	}

	/// The page kept for `key` under configuration `generation`.
	pub fn kept(&self, key: &ProductRoomKey, generation: u32) -> Option<WindowCacheEntry> {
		self.lock_cache().entry(key, generation)
	}

	/// Keep `entry` for `key` under configuration `generation`.
	pub fn keep(&self, key: ProductRoomKey, generation: u32, entry: WindowCacheEntry) {
		self.lock_cache().store(key, generation, entry);
	}

	/// Send `event` to the open screens of `key`. Answers whether one took
	/// it.
	fn send(&self, key: &ProductRoomKey, event: &ProductRoomEvent) -> bool {
		let mut shown = false;
		self.lock_screens().retain(|screen| {
			if screen.key != *key ||
				(matches!(screen.watch, Watch::Reset) &&
					matches!(event, ProductRoomEvent::Feed(_)))
			{
				return !screen.events.is_closed();
			}
			let delivered = screen.events.unbounded_send(event.clone()).is_ok();
			shown |= delivered;
			delivered
		});
		shown
	}

	fn lock_cache(&self) -> std::sync::MutexGuard<'_, ProductRoomCache> {
		self.cache.lock().expect("product room cache mutex poisoned")
	}

	fn lock_screens(&self) -> std::sync::MutexGuard<'_, Vec<OpenScreen>> {
		self.screens.lock().expect("product room screens mutex poisoned")
	}
}
