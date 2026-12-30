//! This install's long-lived X25519 encryption identity.
//!
//! Peers address one device by this key, so it is random rather than derived
//! from the identity entropy: two devices restoring the same identity must not
//! collapse onto the same key. It is created on first use and then persisted,
//! because a regenerated key silently strands peers still addressing the old
//! one.

use crate::{
	platform::{SecretKey, SecretStorage},
	storage::Storage,
};
use tracing::instrument;
use truapi::latest::GenericError;

use crate::host_logic::x25519_seal::X25519PrivateKey;

/// Why the installation could not load or persist its X25519 identity.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum DeviceKeyError {
	/// The host could not read the secret store.
	#[error("device encryption key read failed: {0}")]
	Read(GenericError),
	/// The stored key has the wrong length.
	#[error("malformed stored device encryption key")]
	Malformed,
	/// The platform could not supply randomness.
	#[error("device encryption key generation failed: {0}")]
	Generation(getrandom::Error),
	/// The host could not persist the key.
	#[error("device encryption key write failed: {0}")]
	Write(GenericError),
}

/// Read this device's persisted X25519 encryption secret, generating and
/// storing one on first use.
///
/// Callers that answer pairing must serialize this against themselves; two
/// concurrent generations would each persist and advertise a different key.
#[instrument(skip_all, fields(runtime.method = "device_key.read_or_create"))]
pub async fn read_or_create_device_encryption_secret(
	storage: &(impl SecretStorage + ?Sized),
) -> Result<[u8; 32], DeviceKeyError> {
	let stored = storage
		.read_slot(SecretKey::DeviceEncryptionKey)
		.await
		.map_err(DeviceKeyError::Read)?;
	if let Some(stored) = stored {
		return <[u8; 32]>::try_from(stored.as_slice()).map_err(|_| DeviceKeyError::Malformed);
	}

	let secret = X25519PrivateKey::generate().map_err(DeviceKeyError::Generation)?;
	let secret = *secret.as_bytes();
	store_device_encryption_secret(storage, secret).await?;
	Ok(secret)
}

/// Persist `secret` as this device's X25519 encryption secret, replacing any
/// stored one.
///
/// Callers serialize this against [`read_or_create_device_encryption_secret`]
/// for the same reason that function gives.
#[instrument(skip_all, fields(runtime.method = "device_key.store"))]
pub async fn store_device_encryption_secret(
	storage: &(impl SecretStorage + ?Sized),
	secret: [u8; 32],
) -> Result<(), DeviceKeyError> {
	storage
		.write_slot(SecretKey::DeviceEncryptionKey, secret.to_vec())
		.await
		.map_err(DeviceKeyError::Write)
}

#[cfg(test)]
mod tests;
