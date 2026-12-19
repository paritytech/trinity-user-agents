//! The open screens of product rooms, and the pages kept of closed ones.

use std::sync::{
	Arc, Mutex, OnceLock,
	atomic::{AtomicUsize, Ordering},
};

use futures::{channel::mpsc, future};
use truapi::{CancellationToken, latest::ChatFeedUpdate};

use super::{
	CACHED_PRODUCT_ROOMS, ProductRoomCache, ProductRoomKey, ProductRoomLink, WindowCacheEntry,
	WindowLimits,
};
use crate::host_logic::session::SessionState;

type SessionLink = Box<dyn Fn(CancellationToken) -> Arc<dyn ProductRoomLink> + Send + Sync>;

/// One runtime's route to product rooms, with a separate hub for each login.
#[derive(Default)]
pub struct ProductRoomRoutes {
	link: Option<SessionLink>,
	state: Arc<SessionState>,
	hub: Arc<ProductRoomHub>,
}

impl ProductRoomRoutes {
	/// Bind all new links to one runtime's session state.
	///
	/// Each login gets a new link. A store without a runtime has none.
	pub fn new(state: Arc<SessionState>, link: SessionLink) -> Self {
		Self { state, link: Some(link), hub: Arc::default() }
	}

	/// Ends ownership across all sessions of this runtime.
	///
	/// Cancel this token only when the runtime releases the store.
	pub fn retired(&self) -> &CancellationToken {
		&self.hub.retired
	}

	/// Return the current session's hub, or an unconnected hub while signed out.
	///
	/// The store serializes this lookup with runtime replacement. An old hub
	/// keeps its cancelled lifetime and can never obtain the new link or cache.
	pub fn hub(&mut self) -> Arc<ProductRoomHub> {
		if let Some(link) = &self.link &&
			(self.hub.link.get().is_none() || self.hub.session.is_cancelled())
		{
			let Some(session) = self.state.lifetime() else {
				return Arc::default();
			};
			self.hub = Arc::new(ProductRoomHub {
				retired: self.hub.retired.clone(),
				link: OnceLock::from(link(session.clone())),
				session,
				..ProductRoomHub::default()
			});
		}
		self.hub.clone()
	}
}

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
	session: CancellationToken,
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
	Window(Arc<AtomicUsize>),
	Reset,
}

impl Default for ProductRoomHub {
	fn default() -> Self {
		Self {
			retired: CancellationToken::default(),
			session: CancellationToken::default(),
			link: OnceLock::new(),
			cache: Mutex::new(ProductRoomCache::new(CACHED_PRODUCT_ROOMS)),
			screens: Mutex::new(Vec::new()),
		}
	}
}

impl ProductRoomHub {
	/// Whether this runtime or signing session has ended.
	///
	/// An ended hub cannot serve cached messages or dispatch requests.
	pub fn ended(&self) -> bool {
		self.retired.is_cancelled() || self.session.is_cancelled()
	}

	/// Wake all screens on logout, session replacement or runtime takeover.
	///
	/// Returns immediately if this hub has already ended.
	pub async fn wait_for_end(&self) {
		future::select(self.retired.cancelled(), self.session.cancelled()).await;
	}

	/// Reach the products through `link` from now on. Set-once; answers
	/// whether this call installed it.
	pub fn install_link(&self, link: Arc<dyn ProductRoomLink>) -> bool {
		self.link.set(link).is_ok()
	}

	/// The link to the products, once the runtime installed it.
	pub fn link(&self) -> Option<Arc<dyn ProductRoomLink>> {
		if self.ended() {
			return None;
		}
		self.link.get().cloned()
	}

	/// The events of `key` for one open screen, until the receiver is
	/// dropped.
	///
	/// The screen decrements `pending_deletes` as it applies each queued deletion.
	pub fn open(
		&self,
		key: ProductRoomKey,
		pending_deletes: Arc<AtomicUsize>,
	) -> mpsc::UnboundedReceiver<ProductRoomEvent> {
		self.watch(key, Watch::Window(pending_deletes))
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
	/// their windows. A deletion also affects a cached page scrolled out of view.
	pub fn publish_feed(&self, key: &ProductRoomKey, update: ChatFeedUpdate) {
		if self.ended() {
			return;
		}
		let shown = self.send(key, &ProductRoomEvent::Feed(Box::new(update.clone())));
		if !shown || matches!(update, ChatFeedUpdate::Deleted { .. }) {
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
		if self.ended() {
			return None;
		}
		self.lock_cache().entry(key, generation)
	}

	/// Keep the newest page only once this screen has applied every deletion.
	///
	/// Check under the cache lock so a screen waiting to process a deletion
	/// cannot overwrite the hub's update with the message it still shows.
	pub fn keep(
		&self,
		key: ProductRoomKey,
		generation: u32,
		entry: WindowCacheEntry,
		pending_deletes: &AtomicUsize,
	) {
		let mut cache = self.lock_cache();
		if !self.ended() && pending_deletes.load(Ordering::Acquire) == 0 {
			cache.store(key, generation, entry);
		}
	}

	/// Send `event` to the open screens of `key`. Answers whether one took
	/// it.
	fn send(&self, key: &ProductRoomKey, event: &ProductRoomEvent) -> bool {
		let mut shown = false;
		self.lock_screens().retain(|screen| {
			if screen.key != *key {
				return !screen.events.is_closed();
			}
			if let ProductRoomEvent::Feed(update) = event {
				let Watch::Window(pending_deletes) = &screen.watch else {
					return !screen.events.is_closed();
				};
				if matches!(**update, ChatFeedUpdate::Deleted { .. }) {
					pending_deletes.fetch_add(1, Ordering::Release);
				}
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
