use super::*;

const ITEM: SecretKey = SecretKey::NftItemSecret { public_key: [1; 32] };
const RECEIVE: SecretKey = SecretKey::NftReceiveKey { public_key: [1; 32] };

/// A secret is read back after a restart, so values must survive a new
/// store over the same file, and a key never written reads as absent.
#[test]
fn a_written_value_reads_back_from_a_new_store_and_others_are_absent() {
	let directory = tempfile::tempdir().expect("temporary directory");
	let path = directory.path().join("cleartext-storage.json");
	CliCleartextStorage::new(path.clone()).update(&ITEM, Some(b"secret")).unwrap();

	let reopened = CliCleartextStorage::new(path);
	let stored = reopened.read(&ITEM).unwrap();
	let absent = reopened.read(&RECEIVE).unwrap();

	assert_eq!((stored.as_deref(), absent), (Some(b"secret".as_slice()), None));
}

/// A deleted key reads as absent, the others stay, and deleting a key
/// that was never written succeeds.
#[test]
fn a_deleted_value_reads_as_absent_and_others_stay() {
	let directory = tempfile::tempdir().expect("temporary directory");
	let storage = CliCleartextStorage::new(directory.path().join("cleartext-storage.json"));
	storage.update(&RECEIVE, Some(b"two")).unwrap();
	storage.update(&ITEM, None).unwrap();
	storage.update(&ITEM, Some(b"one")).unwrap();
	storage.update(&ITEM, None).unwrap();

	let gone = storage.read(&ITEM).unwrap();
	let kept = storage.read(&RECEIVE).unwrap();
	assert_eq!((gone, kept.as_deref()), (None, Some(b"two".as_slice())));
}

/// The file holds receive key secrets, so other users must not read it.
#[cfg(unix)]
#[test]
fn the_file_is_readable_by_its_owner_only() {
	let directory = tempfile::tempdir().expect("temporary directory");
	let path = directory.path().join("cleartext-storage.json");
	CliCleartextStorage::new(path.clone()).update(&ITEM, Some(b"secret")).unwrap();

	assert_eq!(file_access::mode(&path), 0o600);
}
