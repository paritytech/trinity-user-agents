use super::*;

const ITEM: SecretKey = SecretKey::NftItemSecret { public_key: [1; 32] };
const RECEIVE: SecretKey = SecretKey::NftReceiveKey { public_key: [1; 32] };

/// A secret is read back after a restart, so values must survive a new
/// store over the same file, and a key never written reads as absent.
#[tokio::test]
async fn a_written_value_reads_back_from_a_new_store_and_others_are_absent() {
	let directory = tempfile::tempdir().expect("temporary directory");
	let path = directory.path().join("cleartext-storage.json");
	CliCleartextStorage::new(path.clone())
		.write_secret(ITEM, b"secret".to_vec())
		.await
		.unwrap();

	let reopened = CliCleartextStorage::new(path);
	let stored = reopened.read_secret(ITEM).await.unwrap();
	let absent = reopened.read_secret(RECEIVE).await.unwrap();

	assert_eq!(stored.as_deref(), Some(b"secret".as_slice()));
	assert_eq!(absent, None);
}

/// A deleted key reads as absent, the others stay, and deleting a key
/// that was never written succeeds.
#[tokio::test]
async fn a_deleted_value_reads_as_absent_and_others_stay() {
	let directory = tempfile::tempdir().expect("temporary directory");
	let storage = CliCleartextStorage::new(directory.path().join("cleartext-storage.json"));
	storage.write_secret(ITEM, b"one".to_vec()).await.unwrap();
	storage.write_secret(RECEIVE, b"two".to_vec()).await.unwrap();

	storage.clear_secret(ITEM).await.unwrap();
	storage
		.clear_secret(SecretKey::NftItemSecret { public_key: [3; 32] })
		.await
		.unwrap();

	assert_eq!(storage.read_secret(ITEM).await.unwrap(), None);
	let kept = storage.read_secret(RECEIVE).await.unwrap();
	assert_eq!(kept.as_deref(), Some(b"two".as_slice()));
}

/// The file holds receive key secrets, so other users must not read it.
#[cfg(unix)]
#[tokio::test]
async fn the_file_is_readable_by_its_owner_only() {
	use std::os::unix::fs::PermissionsExt;

	let directory = tempfile::tempdir().expect("temporary directory");
	let path = directory.path().join("cleartext-storage.json");
	CliCleartextStorage::new(path.clone())
		.write_secret(ITEM, b"secret".to_vec())
		.await
		.unwrap();

	let mode = std::fs::metadata(&path).unwrap().permissions().mode();
	assert_eq!(mode & 0o777, 0o600);
}
