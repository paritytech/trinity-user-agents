use std::collections::HashSet;

use parity_scale_codec::Encode;

use crate::{
	native::{HostCallbacks, HostRejection},
	seity_storage_migration::{
		COMPLETE, CONFLICT, MARKER, legacy_profile_key, migration_complete,
		validate_legacy_profile_value,
	},
};

pub(super) async fn migrate(callbacks: &dyn HostCallbacks) -> Result<(), HostRejection> {
	// Two starts in one process may share this backend. The marker and the
	// copy-before-delete sequence are under one lock, before either can use it.
	static MIGRATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
	let _migration = MIGRATION.lock().await;
	let reject = |reason| HostRejection::Rejected { reason };
	let marker = callbacks.core_storage_read(MARKER.to_vec()).await?;
	if migration_complete(marker.as_deref()).map_err(reject)? {
		return Ok(());
	}
	let keys: HashSet<_> = callbacks.core_storage_keys().await?.into_iter().collect();
	if keys.contains(MARKER) {
		return Err(reject("unreadable Seity profile storage migration marker".into()));
	}
	for old in &keys {
		let Some(key) = legacy_profile_key(old).map_err(reject)? else { continue };
		let value = callbacks.core_storage_read(old.clone()).await?.ok_or_else(|| {
			reject("enumerated Seity profile storage candidate could not be read".into())
		})?;
		if !validate_legacy_profile_value(&key, &value).map_err(reject)? {
			continue;
		}
		let new = key.encode();
		match callbacks.core_storage_read(new.clone()).await? {
			Some(existing) if existing == value => {}, // resumed after a durable copy
			Some(_) => return Err(reject(CONFLICT.into())),
			None if keys.contains(&new) => {
				return Err(reject("new Seity profile storage key could not be read".into()));
			},
			None => callbacks.core_storage_write(new, value).await?,
		}
		callbacks.core_storage_clear(old.clone()).await?;
	}
	callbacks.core_storage_write(MARKER.to_vec(), COMPLETE.to_vec()).await
}

#[cfg(test)]
mod tests;
