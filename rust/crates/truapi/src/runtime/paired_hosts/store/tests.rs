use rusqlite::Connection;

use super::{DeviceSyncCheckpoint, PairingProposalMetadata};
use crate::{store, test_support};

#[test]
fn a_wallet_reopened_after_upgrade_resumes_the_same_pairing_and_progress() {
	let directory = tempfile::tempdir().unwrap();
	let path = directory.path().join(store::CORE_DB_FILE);
	let wallet = [0x12; 32];
	let host = {
		let mut connection = Connection::open(&path).unwrap();
		let migrations = store::core_migrations();
		migrations.to_version(&mut connection, 25).unwrap();
		migrations.to_version(&mut connection, 26).unwrap();
		let host = super::insert(
			&connection,
			&wallet,
			test_support::paired_peer(),
			PairingProposalMetadata::default(),
			10,
		)
		.unwrap();
		super::advance_device_sync_checkpoint(&connection, &wallet, host.pairing_id, 42).unwrap();
		super::save_device_sync_offer(&connection, &wallet, host.pairing_id, "offer").unwrap();
		host
	};

	let connection = Connection::open(path).unwrap();
	let resumed = super::list(&connection, &wallet).unwrap();
	let checkpoint = super::device_sync_checkpoint(&connection, &wallet, host.pairing_id).unwrap();
	assert_eq!(
		(resumed, checkpoint),
		(
			vec![host],
			Some(DeviceSyncCheckpoint {
				outgoing_update_time: Some(42),
				last_sync_offer_id: Some("offer".to_string()),
			}),
		)
	);
}
