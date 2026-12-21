//! The newest page of the product rooms the user opened last, kept in memory.

use std::collections::{HashMap, VecDeque};

use truapi::{ProductId, latest::ChatFeedUpdate};

use super::{WindowCacheEntry, WindowLimits};

/// How many rooms the cache keeps. The room used longest ago goes first.
pub const CACHED_PRODUCT_ROOMS: usize = 32;

/// One room of one product.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProductRoomKey {
	/// The product that hosts the room.
	pub product_id: ProductId,
	/// The room.
	pub room_id: String,
}

/// The newest page of the last rooms the user opened, each for the
/// configuration generation of its room when the page was kept.
#[derive(Debug)]
pub struct ProductRoomCache {
	capacity: usize,
	entries: HashMap<ProductRoomKey, CachedRoom>,
	/// The rooms, the one used last at the end.
	order: VecDeque<ProductRoomKey>,
}

#[derive(Debug)]
struct CachedRoom {
	generation: u32,
	entry: WindowCacheEntry,
}

impl ProductRoomCache {
	/// An empty cache of at most `capacity` rooms.
	pub fn new(capacity: usize) -> Self {
		Self { capacity, entries: HashMap::new(), order: VecDeque::new() }
	}

	/// The page kept for `key` under configuration `generation`. A page kept
	/// under another generation belongs to a configuration the room no
	/// longer has, so it goes.
	pub fn entry(&mut self, key: &ProductRoomKey, generation: u32) -> Option<WindowCacheEntry> {
		let cached = self.entries.get(key)?;
		if cached.generation != generation {
			self.remove(key);
			return None;
		}
		let entry = cached.entry.clone();
		self.touch(key);
		Some(entry)
	}

	/// Keep `entry` for `key` under configuration `generation`.
	pub fn store(&mut self, key: ProductRoomKey, generation: u32, entry: WindowCacheEntry) {
		self.entries.insert(key.clone(), CachedRoom { generation, entry });
		self.touch(&key);
		while self.order.len() > self.capacity {
			if let Some(oldest) = self.order.pop_front() {
				self.entries.remove(&oldest);
			}
		}
	}

	/// Change the page kept for `key`, as an open window would change. A
	/// room with no page stays without one.
	pub fn apply(&mut self, key: &ProductRoomKey, update: ChatFeedUpdate, limits: WindowLimits) {
		if let Some(cached) = self.entries.get_mut(key) {
			cached.entry.apply(update, limits);
		}
	}

	/// Forget the page kept for `key`.
	pub fn remove(&mut self, key: &ProductRoomKey) {
		self.entries.remove(key);
		self.order.retain(|kept| kept != key);
	}

	fn touch(&mut self, key: &ProductRoomKey) {
		self.order.retain(|kept| kept != key);
		self.order.push_back(key.clone());
	}
}

#[cfg(test)]
mod tests;
