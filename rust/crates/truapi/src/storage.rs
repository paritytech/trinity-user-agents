//! Typed access to the concrete settings and secret callbacks.

use crate::platform::{SecretKey, SecretStorage, SettingsKey, SettingsStorage};
use truapi::latest::GenericError;
use zeroize::Zeroizing;

/// The key selects the host callback and the handling of the returned bytes.
pub trait Storage<Key> {
	/// Secret buffers are erased when the caller drops them.
	type Value;

	/// A missing entry is distinct from a failed read.
	fn read_slot(
		&self,
		key: Key,
	) -> impl Future<Output = Result<Option<Self::Value>, GenericError>> + Send;

	/// Replace a stored value.
	fn write_slot(
		&self,
		key: Key,
		value: Vec<u8>,
	) -> impl Future<Output = Result<(), GenericError>> + Send;

	/// Remove the value if it exists.
	fn clear_slot(&self, key: Key) -> impl Future<Output = Result<(), GenericError>> + Send;
}

impl<Host: SettingsStorage + ?Sized> Storage<SettingsKey> for Host {
	type Value = Vec<u8>;

	async fn read_slot(&self, key: SettingsKey) -> Result<Option<Self::Value>, GenericError> {
		self.read_setting(key).await
	}

	async fn write_slot(&self, key: SettingsKey, value: Vec<u8>) -> Result<(), GenericError> {
		self.write_setting(key, value).await
	}

	async fn clear_slot(&self, key: SettingsKey) -> Result<(), GenericError> {
		self.clear_setting(key).await
	}
}

impl<Host: SecretStorage + ?Sized> Storage<SecretKey> for Host {
	type Value = Zeroizing<Vec<u8>>;

	async fn read_slot(&self, key: SecretKey) -> Result<Option<Self::Value>, GenericError> {
		Ok(self.read_secret(key).await?.map(Zeroizing::new))
	}

	async fn write_slot(&self, key: SecretKey, value: Vec<u8>) -> Result<(), GenericError> {
		self.write_secret(key, value).await
	}

	async fn clear_slot(&self, key: SecretKey) -> Result<(), GenericError> {
		self.clear_secret(key).await
	}
}

#[cfg(any(test, feature = "mock"))]
/// Stable string key used by the stub core-storage map.
pub fn core_storage_test_key(key: impl parity_scale_codec::Encode) -> String {
	format!("core:{}", hex::encode(key.encode()))
}
