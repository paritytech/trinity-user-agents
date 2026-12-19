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
	/// The room was declared again, still keeping its messages in the
	/// product, under configuration `generation`, and must be read from its
	/// current source. A screen that finds a later generation leaves the
	/// change to the event of the later declaration, which follows.
	Reset {
		/// The configuration generation the declaration committed.
		generation: u32,
	},
	/// The room was declared again and keeps its messages in the host. Its
	/// screens close, even when a later declaration moves the messages back
	/// to the product before they read this.
	HostStored,
	/// The room is gone. A later use of this id is a different room.
	Deleted,
}

impl ProductRoomEvent {
	/// Keep old screens from writing back a stale page before evicting it.
	pub fn end_declaration(self, hub: &ProductRoomHub, key: &ProductRoomKey) {
		hub.send(key, &self);
		hub.lock_cache().remove(key);
	}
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
	pending_deletes: Arc<AtomicUsize>,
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
		let (events, receiver) = mpsc::unbounded();
		self.lock_screens().push(OpenScreen { key, events, pending_deletes });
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

	/// Discard the cached page and restart the screens of a room declared
	/// again under configuration `generation`.
	pub fn reset(&self, key: &ProductRoomKey, generation: u32) {
		ProductRoomEvent::Reset { generation }.end_declaration(self, key);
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
			let invalidates_cache = match event {
				ProductRoomEvent::Reset { .. } |
				ProductRoomEvent::HostStored |
				ProductRoomEvent::Deleted => true,
				ProductRoomEvent::Feed(update) => {
					matches!(**update, ChatFeedUpdate::Deleted { .. })
				},
			};
			if invalidates_cache {
				screen.pending_deletes.fetch_add(1, Ordering::Release);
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
