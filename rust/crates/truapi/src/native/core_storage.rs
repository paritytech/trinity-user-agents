use super::HostRejection;

/// Synchronous access to the Remote Config override slot, available before runtime startup.
///
/// Pass this backend only to [`CoreRemoteConfigStore::open`](super::CoreRemoteConfigStore::open).
/// The key is a SCALE-encoded
/// [`CoreStorageKey::RemoteConfigOverrides`](crate::platform::CoreStorageKey::RemoteConfigOverrides).
/// Calls run on the caller's thread. Implementations must not re-enter a
/// store holding its write lock.
#[uniffi::export(foreign)]
pub trait HostCoreStorage: Send + Sync {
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
