//! [`CoreFlagStore`], the core's feature flags as a host opens them at app
//! launch, before any runtime exists.

use std::{
	path::PathBuf,
	sync::{Arc, Mutex},
};

use rusqlite::{Connection, named_params};

use super::errors::{NativeCoreDatabaseError, NativeFlagOverrideError};
use crate::{
	CoreFlag, CoreFlagState, CoreFlags, HostRuntime, RemoteFlag,
	store::{Db, DbError, core_db_config},
};

const STORED_OVERRIDES: &str = r#"
	SELECT key, enabled
	FROM core_flag_override
"#;

const STORE_OVERRIDE: &str = r#"
	INSERT INTO core_flag_override (key, enabled)
	VALUES (:key, :enabled)
	ON CONFLICT (key) DO UPDATE SET enabled = excluded.enabled
"#;

const REMOVE_OVERRIDE: &str = r#"
	DELETE FROM core_flag_override
	WHERE key = :key
"#;

/// Whether a host build sets flags from a debug menu.
#[derive(uniffi::Enum)]
pub enum FlagOverrides {
	/// The build has a debug menu: stored overrides apply and new ones are stored.
	Accepted,
	/// The build has none. Stored overrides are ignored and none is accepted.
	Ignored,
}

/// The core's feature flags and the core database that stores their overrides.
///
/// A host opens one at app launch, before any runtime exists, so app code
/// reads a flag from its first screen on. It forwards the on/off values
/// Remote Config holds with [`Self::set_remote_flags`], at each start and on
/// each change, and hands the store to the runtime it builds. That runtime
/// reads the same flags and works on the database the store opened.
#[derive(uniffi::Object)]
pub struct CoreFlagStore {
	table: Arc<CoreFlags>,
	/// The core database, opened once for the store and that runtime.
	pub db: Db,
	/// The directory the core database lives in.
	pub database_directory: PathBuf,
	overrides: FlagOverrides,
	/// Held across each change, so an override is decided, stored and applied
	/// against one Firebase value, and memory matches the database.
	changes: Mutex<()>,
}

#[uniffi::export]
impl CoreFlagStore {
	/// Opens the core database in `database_directory` and its stored overrides.
	///
	/// `database_directory` is an existing, writable directory kept out of
	/// device backups. Stored overrides apply only when `overrides` accepts
	/// them. Every flag without an override is off until
	/// [`Self::set_remote_flags`] forwards its Firebase value. Fails when the
	/// database cannot be opened or read.
	#[uniffi::constructor]
	pub fn open(
		database_directory: String,
		overrides: FlagOverrides,
	) -> Result<Arc<Self>, NativeCoreDatabaseError> {
		let database_directory = PathBuf::from(database_directory);
		let unavailable = |error: DbError| NativeCoreDatabaseError::Unavailable {
			reason: format!("{}: {error}", database_directory.display()),
		};
		let db = futures::executor::block_on(Db::open(core_db_config(&database_directory)))
			.map_err(unavailable)?;
		let table = CoreFlags::default();
		if let FlagOverrides::Accepted = overrides {
			let stored =
				futures::executor::block_on(db.read(stored_overrides)).map_err(unavailable)?;
			for (key, enabled) in stored {
				let declared: Option<CoreFlag> = key.parse().ok();
				if let Some(flag) = declared {
					table.set_override(flag, Some(enabled));
				}
			}
		}
		Ok(Arc::new(Self {
			table: Arc::new(table),
			db,
			database_directory,
			overrides,
			changes: Mutex::new(()),
		}))
	}

	/// Whether `flag` is on: its override, else its Firebase value, else off.
	///
	/// A read of memory, so it is safe to call from any thread at any rate.
	pub fn flag(&self, flag: CoreFlag) -> bool {
		self.table.is_enabled(flag)
	}

	/// Every flag with the values that decide it, for a debug menu to list.
	pub fn flags(&self) -> Vec<CoreFlagState> {
		self.table.states()
	}

	/// Replaces every Firebase value the core holds with the ones in `flags`.
	///
	/// `flags` is every on/off value Remote Config holds, by key. A flag whose
	/// key is missing loses its Firebase value, and a key the core does not
	/// declare is ignored. The core keeps these values in memory, so the host
	/// sends them again at each start.
	pub fn set_remote_flags(&self, flags: Vec<RemoteFlag>) {
		let _changing = self.changes.lock().expect("core flag store mutex poisoned");
		self.table.set_remote_flags(&flags);
	}

	/// Makes `flag` read `enabled`, now and after a restart, whatever Firebase holds.
	///
	/// A toggle back to the value the flag has without an override removes
	/// the override. Fails `Ignored` on a store opened with
	/// [`FlagOverrides::Ignored`], and `NotStored` when the database write
	/// fails. The flag then reads as it did before.
	pub fn set_flag_override(
		&self,
		flag: CoreFlag,
		enabled: bool,
	) -> Result<(), NativeFlagOverrideError> {
		if let FlagOverrides::Ignored = self.overrides {
			return Err(NativeFlagOverrideError::Ignored);
		}
		let _changing = self.changes.lock().expect("core flag store mutex poisoned");
		let stored = self.table.override_for(flag, enabled);
		futures::executor::block_on(self.db.write(move |transaction| {
			match stored {
				Some(enabled) => transaction.execute(
					STORE_OVERRIDE,
					named_params! { ":key": flag.key(), ":enabled": enabled },
				)?,
				None => {
					transaction.execute(REMOVE_OVERRIDE, named_params! { ":key": flag.key() })?
				},
			};
			Ok(())
		}))?;
		self.table.set_override(flag, stored);
		Ok(())
	}
}

impl CoreFlagStore {
	/// Gives `runtime` these flags to read.
	///
	/// Returns whether this call installed them: a runtime takes its flags
	/// once.
	pub fn install_in<Role>(&self, runtime: &HostRuntime<Role>) -> bool {
		runtime.set_flags(self.table.clone())
	}
}

/// Each stored override, as its flag's key and the value it sets.
fn stored_overrides(conn: &Connection) -> Result<Vec<(String, bool)>, DbError> {
	let mut statement = conn.prepare(STORED_OVERRIDES)?;
	let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
	let overrides: Result<Vec<(String, bool)>, rusqlite::Error> = rows.collect();
	Ok(overrides?)
}

#[cfg(test)]
mod tests;
