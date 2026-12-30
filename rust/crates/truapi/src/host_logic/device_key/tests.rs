use super::*;
use crate::{platform::Platform, test_support::StubPlatform};
use std::sync::Arc;

#[test]
fn secret_is_generated_once_and_then_reused() {
	let storage: Arc<dyn Platform> = Arc::new(StubPlatform::default());

	let first =
		futures::executor::block_on(read_or_create_device_encryption_secret(storage.as_ref()))
			.unwrap();
	let second =
		futures::executor::block_on(read_or_create_device_encryption_secret(storage.as_ref()))
			.unwrap();

	// Peers address this device by the matching public key, so regenerating
	// it would strand everyone still holding the old one.
	assert_eq!(first, second);
}

#[test]
fn a_stored_secret_replaces_the_generated_one() {
	let storage: Arc<dyn Platform> = Arc::new(StubPlatform::default());
	futures::executor::block_on(read_or_create_device_encryption_secret(storage.as_ref())).unwrap();

	futures::executor::block_on(store_device_encryption_secret(storage.as_ref(), [7; 32])).unwrap();

	// A host that announced a key of its own before the core kept one hands
	// it over; reading back anything else strands the peers addressing it.
	assert_eq!(
		futures::executor::block_on(read_or_create_device_encryption_secret(storage.as_ref()))
			.unwrap(),
		[7; 32]
	);
}

#[tokio::test]
async fn malformed_secret_is_never_replaced() {
	let storage = crate::memory_secret_storage::MemorySecretStorage::default();
	storage.write_secret(SecretKey::DeviceEncryptionKey, vec![7; 31]).await.unwrap();
	std::assert_matches!(
		read_or_create_device_encryption_secret(&storage).await,
		Err(DeviceKeyError::Malformed)
	);
	assert_eq!(
		(storage.calls(), storage.stored()),
		(2, std::collections::HashMap::from([(vec![9], vec![7; 31])])),
		"an unreadable identity must survive the read without a replacement write"
	);
}
