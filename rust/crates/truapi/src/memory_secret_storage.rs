//! In-memory secret store for tests.

use crate::platform::{SecretKey, SecretStorage};
use truapi::latest::GenericError;

/// Encrypted storage in memory, for tests.
#[derive(Default)]
pub struct MemorySecretStorage {
	values: std::sync::Mutex<std::collections::HashMap<Vec<u8>, Vec<u8>>>,
	calls: std::sync::atomic::AtomicUsize,
}

impl MemorySecretStorage {
	/// Every stored value by key.
	pub fn stored(&self) -> std::collections::HashMap<Vec<u8>, Vec<u8>> {
		self.values.lock().expect("storage mutex poisoned").clone()
	}

	/// How many reads, writes and deletes the storage has served.
	pub fn calls(&self) -> usize {
		self.calls.load(std::sync::atomic::Ordering::Relaxed)
	}

	fn values(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<Vec<u8>, Vec<u8>>> {
		self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
		self.values.lock().expect("storage mutex poisoned")
	}
}

#[async_trait::async_trait]
impl SecretStorage for MemorySecretStorage {
	async fn read_secret(&self, key: SecretKey) -> Result<Option<Vec<u8>>, GenericError> {
		Ok(self.values().get(&key.storage_key()).cloned())
	}

	async fn write_secret(&self, key: SecretKey, value: Vec<u8>) -> Result<(), GenericError> {
		self.values().insert(key.storage_key(), value);
		Ok(())
	}

	async fn clear_secret(&self, key: SecretKey) -> Result<(), GenericError> {
		self.values().remove(&key.storage_key());
		Ok(())
	}
}
