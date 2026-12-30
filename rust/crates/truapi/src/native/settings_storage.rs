use parity_scale_codec::Encode;
use tokio::runtime::{Handle, RuntimeFlavor};
use truapi::latest::GenericError;

use super::HostRejection;
use crate::platform::{SecretKey, SettingsKey, SettingsStorage};

/// Synchronous access to the host's core storage, available before runtime startup.
///
/// Keys are SCALE-encoded [`SettingsKey`](crate::platform::SettingsKey) values.
/// Calls run on the caller's thread. Implementations must not re-enter a
/// store holding its write lock.
#[uniffi::export(foreign)]
pub trait HostSettingsStorage: Send + Sync {
	/// Returns the stored bytes, or `None` if the slot is absent.
	///
	/// An unreadable slot must return an error so an edit cannot overwrite it.
	fn read(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection>;

	/// Replaces the slot.
	///
	/// Report a failed save before the caller publishes the new value.
	fn write(&self, key: Vec<u8>, value: Vec<u8>) -> Result<(), HostRejection>;

	/// Removes the slot.
	///
	/// Clearing an absent slot succeeds. Report a failed removal to the caller.
	fn clear(&self, key: Vec<u8>) -> Result<(), HostRejection>;
}

#[async_trait::async_trait]
impl<T: HostSettingsStorage + ?Sized> SettingsStorage for T {
	async fn read_setting(&self, key: SettingsKey) -> Result<Option<Vec<u8>>, GenericError> {
		storage_call(|| self.read(key.encode())).map_err(GenericError::from)
	}

	async fn write_setting(&self, key: SettingsKey, value: Vec<u8>) -> Result<(), GenericError> {
		storage_call(|| self.write(key.encode(), value)).map_err(GenericError::from)
	}

	async fn clear_setting(&self, key: SettingsKey) -> Result<(), GenericError> {
		storage_call(|| self.clear(key.encode())).map_err(GenericError::from)
	}
}

// A keystore call can stall other tasks on a native worker. Only the
// multithreaded runtime can hand those tasks to another worker.
fn storage_call<Output>(call: impl FnOnce() -> Output) -> Output {
	if Handle::try_current()
		.is_ok_and(|handle| handle.runtime_flavor() == RuntimeFlavor::MultiThread)
	{
		tokio::task::block_in_place(call)
	} else {
		call()
	}
}

/// Identifier used by the host for the installation's X25519 secret.
#[uniffi::export]
pub fn device_encryption_storage_key() -> Vec<u8> {
	SecretKey::DeviceEncryptionKey.storage_key()
}
