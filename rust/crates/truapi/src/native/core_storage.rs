use super::HostRejection;

/// Synchronous access to the host's core storage, available before runtime startup.
///
/// Keys are SCALE-encoded [`CoreStorageKey`](crate::platform::CoreStorageKey) values.
/// Calls run on the caller's thread. Implementations must not re-enter a
/// store holding its write lock.
#[uniffi::export(foreign)]
pub trait NativeCoreStorage: Send + Sync {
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
