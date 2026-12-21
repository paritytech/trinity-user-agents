//! [`CoreRemoteConfigStore`], the core's Remote Config values as a host opens
//! them at app launch, before any runtime exists.

use std::{
	path::{Path, PathBuf},
	sync::Arc,
};

use rusqlite::{Connection, named_params};
use tokio::sync::watch;

use super::{
	NativeRuntimeConfigError, NativeSubscription,
	errors::{NativeCoreDatabaseError, NativeRemoteConfigOverrideError},
	executor,
};
use crate::{
	CoreRemoteConfig, CoreRemoteConfigRawValue, CoreRemoteConfigState, CoreRemoteConfigTable,
	CoreRemoteConfigValue, HostRuntime,
	store::{Db, DbError, core_db_config},
};

const STORED_OVERRIDES: &str = r#"
	SELECT name, value
	FROM core_remote_config_override
"#;

const STORE_OVERRIDE: &str = r#"
	INSERT INTO core_remote_config_override (name, value)
	VALUES (:name, :value)
	ON CONFLICT (name) DO UPDATE SET value = excluded.value
"#;

const REMOVE_OVERRIDE: &str = r#"
	DELETE FROM core_remote_config_override
	WHERE name = :name
"#;

const CLEAR_OVERRIDES: &str = r#"
	DELETE FROM core_remote_config_override
"#;

/// A native reader that follows changes to the store.
#[uniffi::export(foreign)]
pub trait NativeRemoteConfigObserver: Send + Sync {
	/// Read the latest state after one or more changes.
	///
	/// Runs on a native worker thread. A callback in progress can finish
	/// after cancellation.
	fn on_change(&self);
}

/// Whether a host build sets Remote Config values from a debug menu.
#[derive(uniffi::Enum)]
pub enum CoreRemoteConfigOverrides {
	/// The build has a debug menu.
	///
	/// Stored overrides apply and new ones are stored.
	Accepted,
	/// The build has none.
	///
	/// Stored overrides are ignored and none is accepted.
	Ignored,
}

/// The core's Remote Config values and the core database that stores their overrides.
///
/// A host opens one at app launch, before any runtime exists, so app code
/// reads a key from its first screen on. It forwards the strings Remote
/// Config holds with [`Self::set_remote_values`], at each start and after
/// each activation, and hands the store to the runtime it builds. That
/// runtime reads the same values and works on the database the store opened.
///
/// A store whose database did not open still answers every read from the
/// values the host forwards, so a broken database cannot hide Remote Config
/// from the app. It holds no override and stores none, and no runtime starts
/// on it.
#[derive(uniffi::Object)]
pub struct CoreRemoteConfigStore {
	/// Live values shared with the runtime so reads never touch SQLite.
	table: Arc<CoreRemoteConfigTable>,
	changes: watch::Sender<()>,
	/// The core database, opened once for the store and that runtime, or why
	/// it did not open.
	///
	/// A database writer must never read or update this store. An override
	/// holds the table's write lock while waiting for the database writer.
	pub db: Result<Db, NativeCoreDatabaseError>,
	/// The directory the core database lives in.
	pub database_directory: PathBuf,
	overrides: CoreRemoteConfigOverrides,
}

#[uniffi::export]
impl CoreRemoteConfigStore {
	/// Opens the core database in `database_directory` and its stored overrides.
	///
	/// `database_directory` is an existing, writable directory kept out of
	/// device backups. Stored overrides apply only when `overrides` accepts
	/// them. Every key without an override reads its
	/// [`CoreRemoteConfig::default_value`] until [`Self::set_remote_values`]
	/// forwards its Firebase value. A database that cannot be opened or read
	/// does not fail the open: [`Self::set_override`] and the runtime built
	/// from the store say why, starting with the directory.
	#[uniffi::constructor]
	pub fn open(database_directory: String, overrides: CoreRemoteConfigOverrides) -> Arc<Self> {
		let database_directory = PathBuf::from(database_directory);
		let table = CoreRemoteConfigTable::default();
		let db = open_database(&database_directory, &overrides, &table);
		Arc::new(Self {
			table: Arc::new(table),
			changes: watch::Sender::new(()),
			db,
			database_directory,
			overrides,
		})
	}

	/// What `key` reads: its override, else its Firebase value, else its fallback.
	///
	/// The fallback is [`CoreRemoteConfig::default_value`], so the answer is
	/// always of the type the key declares. Reads share the table and wait
	/// for an override being saved to SQLite.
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
	/// override. Fails `NotAccepted` on a store opened with
	/// [`CoreRemoteConfigOverrides::Ignored`], `WrongType` when `value` is not
	/// of the type the key declares, and `NotStored` when the database did
	/// not open or its write fails. The key then reads as it did before.
	pub fn set_override(
		&self,
		key: CoreRemoteConfig,
		value: CoreRemoteConfigValue,
	) -> Result<(), NativeRemoteConfigOverrideError> {
		let db = self.override_database()?;
		let changed = self.table.set_override(key, value, |stored| {
			futures::executor::block_on(db.write(move |transaction| {
				match stored {
					Some(value) => transaction.execute(
						STORE_OVERRIDE,
						named_params! { ":name": key.name(), ":value": value },
					)?,
					None => {
						transaction.execute(REMOVE_OVERRIDE, named_params! { ":name": key.name() })?
					},
				};
				Ok(())
			})).map_err(NativeRemoteConfigOverrideError::from)
		})?;
		if changed {
			self.changes.send_replace(());
		}
		Ok(())
	}

	/// Removes all device overrides without changing the activated Firebase values.
	///
	/// Returns `NotAccepted` when overrides are disabled or `NotStored` when
	/// the database is unavailable or rejects the deletion. Either failure
	/// leaves every override in place.
	pub fn clear_overrides(&self) -> Result<(), NativeRemoteConfigOverrideError> {
		let db = self.override_database()?;
		let changed = self.table.clear_overrides(|| {
			futures::executor::block_on(db.write(|transaction| {
				transaction.execute(CLEAR_OVERRIDES, [])?;
				Ok(())
			}))
		})?;
		if changed {
			self.changes.send_replace(());
		}
		Ok(())
	}
}

impl CoreRemoteConfigStore {
	fn override_database(&self) -> Result<&Db, NativeRemoteConfigOverrideError> {
		if let CoreRemoteConfigOverrides::Ignored = self.overrides {
			return Err(NativeRemoteConfigOverrideError::NotAccepted);
		}
		self.db.as_ref().map_err(|error| NativeRemoteConfigOverrideError::NotStored {
			reason: error.to_string(),
		})
	}

	/// Gives `runtime` these values to read.
	///
	/// Returns whether this call installed them: a runtime takes its Remote
	/// Config values once.
	pub fn install_in<Role>(&self, runtime: &HostRuntime<Role>) -> bool {
		runtime.set_remote_config(self.table.clone())
	}
}

/// Opens the core database in `directory` and, when `overrides` accepts them,
/// restores the overrides it stores into `table`.
fn open_database(
	directory: &Path,
	overrides: &CoreRemoteConfigOverrides,
	table: &CoreRemoteConfigTable,
) -> Result<Db, NativeCoreDatabaseError> {
	let unavailable = |error: DbError| NativeCoreDatabaseError::Unavailable {
		reason: format!("{}: {error}", directory.display()),
	};
	let db =
		futures::executor::block_on(Db::open(core_db_config(directory))).map_err(unavailable)?;
	if let CoreRemoteConfigOverrides::Accepted = overrides {
		let stored = futures::executor::block_on(db.read(stored_overrides)).map_err(unavailable)?;
		table.restore_overrides(&stored);
	}
	Ok(db)
}

/// Each stored override, as its key's name and the string its value wrote.
fn stored_overrides(conn: &Connection) -> Result<Vec<CoreRemoteConfigRawValue>, DbError> {
	let mut statement = conn.prepare(STORED_OVERRIDES)?;
	let rows = statement.query_map([], |row| {
		Ok(CoreRemoteConfigRawValue { name: row.get(0)?, raw: row.get(1)? })
	})?;
	let overrides: Result<Vec<CoreRemoteConfigRawValue>, rusqlite::Error> = rows.collect();
	Ok(overrides?)
}

#[cfg(test)]
mod tests;
