//! [`CoreRemoteConfigStore`], the core's Remote Config values as a host opens
//! them at app launch, before any runtime exists.

use std::{collections::BTreeMap, sync::Arc};

use parity_scale_codec::{DecodeAll, Encode};
use tokio::sync::watch;

use super::{
	HostRejection, NativeRemoteConfigOverrideError, NativeRuntimeConfigError, NativeSubscription,
	executor,
};
use crate::{
	CoreRemoteConfig, CoreRemoteConfigRawValue, CoreRemoteConfigState, CoreRemoteConfigTable,
	CoreRemoteConfigValue, HostRuntime, platform::CoreStorageKey,
};

/// Synchronous access to the host's core storage before a runtime exists.
///
/// Keys are SCALE-encoded [`CoreStorageKey`]s. Calls run on the caller's
/// thread and must not call back into the Remote Config store.
#[uniffi::export(foreign)]
pub trait NativeCoreStorage: Send + Sync {
	/// Returns the stored bytes, or `None` if the slot is absent.
	fn read(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection>;

	/// Replaces the slot, reporting a failed save to the caller.
	fn write(&self, key: Vec<u8>, value: Vec<u8>) -> Result<(), HostRejection>;

	/// Removes the slot. Clearing an absent slot succeeds.
	fn clear(&self, key: Vec<u8>) -> Result<(), HostRejection>;
}

/// A native reader that follows changes to the store.
#[uniffi::export(foreign)]
pub trait NativeRemoteConfigObserver: Send + Sync {
	/// Read the latest state after one or more changes.
	///
	/// Runs on a native worker thread. A callback in progress can finish
	/// after cancellation.
	fn on_change(&self);
}

/// The live Remote Config values shared by a native host and its runtime.
///
/// The host opens the store before the runtime starts and forwards activated
/// Firebase values at launch and after each activation.
#[derive(uniffi::Object)]
pub struct CoreRemoteConfigStore {
	table: Arc<CoreRemoteConfigTable>,
	changes: watch::Sender<()>,
	storage: Option<Arc<dyn NativeCoreStorage>>,
}

#[uniffi::export]
impl CoreRemoteConfigStore {
	/// Restores device overrides before the first read.
	///
	/// Builds without a debug menu pass `None` to skip storage and reject
	/// edits. An unreadable slot leaves Firebase and defaults available.
	#[uniffi::constructor]
	pub fn open(storage: Option<Arc<dyn NativeCoreStorage>>) -> Arc<Self> {
		let table = CoreRemoteConfigTable::default();
		if let Some(backend) = &storage &&
			let Ok(saved) = read_overrides(backend.as_ref())
		{
			let values: Vec<_> = saved
				.into_iter()
				.map(|(name, raw)| CoreRemoteConfigRawValue { name, raw })
				.collect();
			table.restore_overrides(&values);
		}
		Arc::new(Self { table: Arc::new(table), changes: watch::Sender::new(()), storage })
	}

	/// What `key` reads: its override, else its Firebase value, else its fallback.
	///
	/// The fallback is [`CoreRemoteConfig::default_value`], so the answer is
	/// always of the type the key declares. Reads share the table and wait
	/// for an override being saved.
	pub fn value(&self, key: CoreRemoteConfig) -> CoreRemoteConfigValue {
		self.table.value(key)
	}

	/// Every key with the values that decide it, for a debug menu to list.
	///
	/// Its keys are also the ones a host forwards from Remote Config.
	pub fn states(&self) -> Vec<CoreRemoteConfigState> {
		self.table.states()
	}

	/// Signals changes to a declared key's Firebase value or override.
	///
	/// Subscribe before reading [`Self::states`] to avoid missing a change.
	/// There is no initial signal. Changes can coalesce. Cancelling or dropping
	/// the subscription stops delivery. Fails if the native executor cannot start.
	pub fn observe_changes(
		&self,
		observer: Arc<dyn NativeRemoteConfigObserver>,
	) -> Result<Arc<NativeSubscription>, NativeRuntimeConfigError> {
		let executor = executor::shared_native_executor().map_err(|error| {
			NativeRuntimeConfigError::RuntimeUnavailable { reason: error.to_string() }
		})?;
		let mut changes = self.changes.subscribe();
		Ok(executor.spawner().spawn_observation(async move {
			while changes.changed().await.is_ok() {
				observer.on_change();
			}
		}))
	}

	/// Replaces every Firebase value the core holds with the ones in `values`.
	///
	/// `values` is the string Remote Config holds for each key the core
	/// declares, left out for a key Firebase lacks. The core reads each string
	/// as the type its key declares and drops one that is not of that type. A
	/// key missing from `values` loses its Firebase value. The core keeps
	/// these values in memory, so the host sends them again at each start.
	pub fn set_remote_values(&self, values: Vec<CoreRemoteConfigRawValue>) {
		if self.table.set_remote_values(&values) {
			self.changes.send_replace(());
		}
	}

	/// Makes `key` read `value`, now and after a restart, whatever Firebase holds.
	///
	/// An edit back to the value the key has without an override removes the
	/// override. Fails if edits are disabled, the type is wrong or storage
	/// fails. In each case the visible values stay unchanged.
	pub fn set_override(
		&self,
		key: CoreRemoteConfig,
		value: CoreRemoteConfigValue,
	) -> Result<(), NativeRemoteConfigOverrideError> {
		let storage = self.storage()?;
		let changed = self.table.set_override(key, value, |stored| {
			let mut overrides = read_overrides(storage)?;
			match stored {
				Some(raw) => {
					overrides.insert(key.name().to_owned(), raw);
				},
				None => {
					overrides.remove(key.name());
				},
			}
			let slot = CoreStorageKey::RemoteConfigOverrides.encode();
			if overrides.is_empty() {
				storage.clear(slot)?;
			} else {
				storage.write(slot, overrides.encode())?;
			}
			Ok::<_, NativeRemoteConfigOverrideError>(())
		})?;
		if changed {
			self.changes.send_replace(());
		}
		Ok(())
	}

	/// Removes all device overrides without changing the activated Firebase values.
	///
	/// Returns `NotAccepted` when overrides are disabled or `NotStored` when
	/// the host rejects the deletion. Either failure leaves every override in place.
	pub fn clear_overrides(&self) -> Result<(), NativeRemoteConfigOverrideError> {
		let storage = self.storage()?;
		let changed = self
			.table
			.clear_overrides(|| storage.clear(CoreStorageKey::RemoteConfigOverrides.encode()))?;
		if changed {
			self.changes.send_replace(());
		}
		Ok(())
	}
}

impl CoreRemoteConfigStore {
	fn storage(&self) -> Result<&dyn NativeCoreStorage, NativeRemoteConfigOverrideError> {
		self.storage.as_deref().ok_or(NativeRemoteConfigOverrideError::NotAccepted)
	}

	/// Gives `runtime` these values to read.
	///
	/// Returns whether this call installed them: a runtime takes its Remote
	/// Config values once.
	pub fn install_in<Role>(&self, runtime: &HostRuntime<Role>) -> bool {
		runtime.set_remote_config(self.table.clone())
	}
}

fn read_overrides(
	storage: &dyn NativeCoreStorage,
) -> Result<BTreeMap<String, String>, HostRejection> {
	let Some(bytes) = storage.read(CoreStorageKey::RemoteConfigOverrides.encode())? else {
		return Ok(BTreeMap::new());
	};
	Ok(BTreeMap::decode_all(&mut bytes.as_slice()).unwrap_or_default())
}

#[cfg(test)]
mod tests;
