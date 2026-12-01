//! Retained allowance scopes and paired-session storage encoding.

use crate::platform::{CoreStorage, CoreStorageKey, ProductId, StackRun, Stamped};
use parity_scale_codec::{Decode, Encode};
use truapi::latest::GenericError;

use super::{authority::AuthorityError, sso_remote::SsoSessionKey};
use crate::host_logic::session::{SessionInfo, SsoSessionInfo};

/// Chain resource an allowance key grants access to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Encode, Decode)]
pub enum AllowanceResource {
	/// Bulletin-chain transaction storage.
	Bulletin,
	/// People-chain statement store.
	StatementStore,
}

/// Canonical wallet and optional paired channel owning in-memory grants.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct GrantScope {
	root_public_key: [u8; 32],
	channel: Option<SsoSessionKey>,
}

impl GrantScope {
	/// Use session identity directly, without interpreting an authority token.
	pub fn from_session(session: &SessionInfo) -> Self {
		Self {
			root_public_key: session.public_key,
			channel: session.sso.as_ref().map(SsoSessionKey::from_session),
		}
	}

	/// Whether this owner remains selected by the canonical session.
	pub fn matches(self, state: &crate::host_logic::session::SessionState) -> bool {
		state
			.current()
			.as_ref()
			.is_some_and(|session| Self::from_session(session) == self)
	}
}

/// Memory-cache key: `(session, product_id, resource)`.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct AllowanceCacheKey {
	session: GrantScope,
	product_id: ProductId,
	resource: AllowanceResource,
}

impl AllowanceCacheKey {
	/// Key for the wallet and authenticated channel that received this grant.
	pub fn new(session: &SessionInfo, product_id: &ProductId, resource: AllowanceResource) -> Self {
		Self {
			session: GrantScope::from_session(session),
			product_id: product_id.clone(),
			resource,
		}
	}

	/// Whether this key belongs to `session`.
	pub fn is_for_session(&self, session: GrantScope) -> bool {
		self.session == session
	}

	/// Whether this key belongs to the given product.
	pub fn is_for_product(&self, product_id: &ProductId) -> bool {
		&self.product_id == product_id
	}
}

#[derive(Clone, Encode, Decode)]
struct StoredAllowanceEntry {
	product_id: ProductId,
	resource: AllowanceResource,
	slot_account_key: Vec<u8>,
}

/// Read the persisted allowance key for `(product_id, resource)`, if any.
pub async fn read_allowance_key(
	storage: &(impl CoreStorage + ?Sized),
	run: &StackRun,
	session: &SessionInfo,
	product_id: &ProductId,
	resource: AllowanceResource,
) -> Result<Option<Vec<u8>>, AuthorityError> {
	let entries = read_entries(storage, run, session).await?;
	Ok(entries
		.into_iter()
		.find(|entry| &entry.product_id == product_id && entry.resource == resource)
		.map(|entry| entry.slot_account_key))
}

/// Persist an allowance key, replacing any prior key for the same
/// `(product_id, resource)`.
///
/// Keys a later run of the stack stored are left as they are, and this key
/// is not stored: a runtime started from an older copy of the descriptor
/// must not write over them.
pub async fn write_allowance_key(
	storage: &(impl CoreStorage + ?Sized),
	run: &StackRun,
	session: &SessionInfo,
	product_id: &ProductId,
	resource: AllowanceResource,
	slot_account_key: Vec<u8>,
) -> Result<(), AuthorityError> {
	let stored = storage.read_core_storage(storage_key(session)?).await.map_err(storage_error)?;
	if stored.as_deref().is_some_and(|blob| run.later_run_stamped(blob)) {
		tracing::warn!(
			"allowance keys a later run of the stack stored are kept; not storing this one"
		);
		return Ok(());
	}
	let mut entries = entries_in(run, stored.as_deref())?;
	entries.retain(|entry| !(&entry.product_id == product_id && entry.resource == resource));
	entries.push(StoredAllowanceEntry {
		product_id: product_id.clone(),
		resource,
		slot_account_key,
	});
	storage
		.write_core_storage(storage_key(session)?, encode_entries(run, entries))
		.await
		.map_err(storage_error)
}

/// Remove the persisted allowance key for `(product_id, resource)`; a miss is
/// not an error.
pub async fn remove_allowance_key(
	storage: &(impl CoreStorage + ?Sized),
	run: &StackRun,
	session: &SessionInfo,
	product_id: &ProductId,
	resource: AllowanceResource,
) -> Result<(), AuthorityError> {
	let mut entries = read_entries(storage, run, session).await?;
	let before = entries.len();
	entries.retain(|entry| !(&entry.product_id == product_id && entry.resource == resource));
	if entries.len() == before {
		return Ok(());
	}
	storage
		.write_core_storage(storage_key(session)?, encode_entries(run, entries))
		.await
		.map_err(storage_error)
}

/// Remove every persisted allowance key for `product_id` in the active SSO
/// session while preserving entries owned by other products.
///
/// Keys stored in an earlier run, or without a run, are cleared whole rather
/// than sorted by product: the product's key must not come back when the
/// stack returns to that run, and this run would replace them on its next
/// write anyway. Keys a later run stored lose the product's entries and keep
/// that run's stamp, so the key does not come back when the later run starts
/// again.
pub async fn clear_product_allowance_keys(
	storage: &(impl CoreStorage + ?Sized),
	run: &StackRun,
	session: &SessionInfo,
	product_id: &ProductId,
) -> Result<(), AuthorityError> {
	let key = storage_key(session)?;
	let Some(blob) = storage.read_core_storage(key.clone()).await.map_err(storage_error)? else {
		return Ok(());
	};
	let (later_run, stored) = match run.read(&blob) {
		Stamped::ThisRun(value) => (None, Some(value)),
		Stamped::LaterRun { run, value } => (Some(run), Some(value)),
		Stamped::Stale => (None, None),
	};
	let Some(mut entries) = stored.and_then(|value| decode_entries(value).ok()) else {
		return storage.clear_core_storage(key).await.map_err(storage_error);
	};
	let before = entries.len();
	entries.retain(|entry| &entry.product_id != product_id);
	if entries.len() == before {
		return Ok(());
	}
	if entries.is_empty() {
		storage.clear_core_storage(key).await.map_err(storage_error)
	} else {
		storage
			.write_core_storage(key, encode_entries(later_run.as_ref().unwrap_or(run), entries))
			.await
			.map_err(storage_error)
	}
}

/// Drop every persisted allowance key belonging to the session.
pub async fn clear_session_allowance_keys(
	storage: &(impl CoreStorage + ?Sized),
	session: &SessionInfo,
) -> Result<(), AuthorityError> {
	storage.clear_core_storage(storage_key(session)?).await.map_err(storage_error)
}

/// The keys stored for `session` in `run`. Keys stored in another run of the
/// chains name slot accounts that are not this run's, so they read as none.
async fn read_entries(
	storage: &(impl CoreStorage + ?Sized),
	run: &StackRun,
	session: &SessionInfo,
) -> Result<Vec<StoredAllowanceEntry>, AuthorityError> {
	let stored = storage.read_core_storage(storage_key(session)?).await.map_err(storage_error)?;
	entries_in(run, stored.as_deref())
}

/// The keys in `stored`, a value read from storage, that `run` stamped.
fn entries_in(
	run: &StackRun,
	stored: Option<&[u8]>,
) -> Result<Vec<StoredAllowanceEntry>, AuthorityError> {
	match stored.and_then(|blob| run.read_stamped(blob)) {
		Some(blob) => decode_entries(blob),
		None => Ok(Vec::new()),
	}
}

/// `entries` as stored in `run`, which [`read_entries`] reads back in it.
fn encode_entries(run: &StackRun, entries: Vec<StoredAllowanceEntry>) -> Vec<u8> {
	run.stamp(&entries.encode())
}

fn decode_entries(blob: &[u8]) -> Result<Vec<StoredAllowanceEntry>, AuthorityError> {
	let mut input = blob;
	let entries = Vec::<StoredAllowanceEntry>::decode(&mut input).map_err(|err| {
		AuthorityError::Unknown { reason: format!("invalid persisted allowance keys: {err}") }
	})?;
	if !input.is_empty() {
		return Err(AuthorityError::Unknown {
			reason: "invalid persisted allowance keys: trailing bytes".to_string(),
		});
	}
	Ok(entries)
}

fn storage_key(session: &SessionInfo) -> Result<CoreStorageKey, AuthorityError> {
	Ok(CoreStorageKey::AllowanceKeys {
		session_id: session_storage_id(session.sso.as_ref().ok_or(AuthorityError::Disconnected)?),
	})
}

pub fn session_storage_id(session: &SsoSessionInfo) -> String {
	let mut bytes = Vec::with_capacity(64);
	bytes.extend_from_slice(&session.session_id_own);
	bytes.extend_from_slice(&session.session_id_peer);
	hex::encode(bytes)
}

fn storage_error(err: GenericError) -> AuthorityError {
	AuthorityError::Unknown { reason: format!("allowance storage failed: {}", err.reason) }
}

/// Allowance period clock, using web-time on browsers to avoid SystemTime panics.
pub fn current_unix_secs() -> Result<u64, AuthorityError> {
	#[cfg(not(target_arch = "wasm32"))]
	use std::time::{SystemTime, UNIX_EPOCH};
	#[cfg(target_arch = "wasm32")]
	use web_time::{SystemTime, UNIX_EPOCH};

	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map(|duration| duration.as_secs())
		.map_err(|_| AuthorityError::Unavailable {
			reason: "system clock before UNIX epoch".to_string(),
		})
}

#[cfg(test)]
mod tests;
