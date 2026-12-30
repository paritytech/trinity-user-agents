//! Exclusive access to a statement slot or replay ledger while it is in use.

use core::hash::Hash;
use std::{
	collections::HashMap,
	sync::{Arc, Mutex, Weak},
};

use futures::lock::{Mutex as AsyncMutex, OwnedMutexGuard};

/// Operations on the same key wait for each other. Unrelated keys can proceed.
pub struct KeyedLocks<Key> {
	locks: Mutex<HashMap<Key, Weak<AsyncMutex<()>>>>,
}

impl<Key> Default for KeyedLocks<Key> {
	fn default() -> Self {
		Self { locks: Mutex::default() }
	}
}

impl<Key: Eq + Hash> KeyedLocks<Key> {
	/// Hold the lock for `key` until the guard is dropped.
	///
	/// # Panics
	///
	/// Panics if another thread poisoned the lock map.
	pub async fn lock(&self, key: Key) -> OwnedMutexGuard<()> {
		let lock = {
			let mut locks = self.locks.lock().expect("lock map poisoned");
			locks.retain(|_, lock| lock.strong_count() > 0);
			let entry = locks.entry(key).or_default();
			entry.upgrade().unwrap_or_else(|| {
				let lock = Arc::new(AsyncMutex::new(()));
				*entry = Arc::downgrade(&lock);
				lock
			})
		};
		lock.lock_owned().await
	}
}
