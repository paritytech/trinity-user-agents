use super::{ENTROPY, Fixture, OTHER_ENTROPY};
use crate::runtime::paired_hosts::{
	DeviceSyncCheckpoint, DeviceSyncError, PairHostOutcome, PairedHosts, PairingId,
};

async fn assert_inactive(hosts: &PairedHosts, id: PairingId) {
	assert_eq!(
		(
			hosts.device_sync_checkpoint(id).await,
			hosts.advance_device_sync_checkpoint(id, 30).await,
			hosts.save_device_sync_offer(id, "late".to_string()).await,
		),
		(
			Err(DeviceSyncError::NotPaired),
			Err(DeviceSyncError::NotPaired),
			Err(DeviceSyncError::NotPaired),
		)
	);
}

async fn pair_and_check_fresh_sync(fixture: &Fixture, previous: PairingId) {
	let hosts = fixture.hosts();
	let outcome = hosts.pair(fixture.code()).await.unwrap();
	let PairHostOutcome::Paired { host } = outcome else {
		panic!("expected a new pairing, got {outcome:?}")
	};
	assert_inactive(hosts, previous).await;
	assert_eq!(
		hosts.device_sync_checkpoint(host.pairing_id).await,
		Ok(DeviceSyncCheckpoint::default())
	);
}

#[test]
fn sync_updates_are_silent_and_a_late_acknowledgement_cannot_rewind_progress() {
	use futures::{FutureExt, StreamExt};

	let fixture = Fixture::accepting(&[]);
	let hosts = fixture.hosts();
	let mut changes = hosts.observe();

	futures::executor::block_on(async {
		let id = fixture.store_host(ENTROPY, fixture.peer, 10).await.pairing_id;
		let start = hosts.device_sync_checkpoint(id).await.unwrap();
		hosts.save_device_sync_offer(id, "first".to_string()).await.unwrap();
		hosts.advance_device_sync_checkpoint(id, 1_800_000_000_100).await.unwrap();
		let acknowledged = hosts.device_sync_checkpoint(id).await.unwrap();
		hosts.save_device_sync_offer(id, "second".to_string()).await.unwrap();
		hosts.advance_device_sync_checkpoint(id, 1_800_000_000_050).await.unwrap();

		assert_eq!(
			(
				start,
				acknowledged,
				hosts.device_sync_checkpoint(id).await,
				changes.next().now_or_never()
			),
			(
				DeviceSyncCheckpoint::default(),
				DeviceSyncCheckpoint {
					outgoing_update_time: Some(1_800_000_000_100),
					last_sync_offer_id: Some("first".to_string()),
				},
				Ok(DeviceSyncCheckpoint {
					outgoing_update_time: Some(1_800_000_000_100),
					last_sync_offer_id: Some("second".to_string()),
				}),
				None,
			)
		);
	});
}

#[test]
fn late_replies_cannot_advance_a_fresh_pairing_even_with_the_same_keys() {
	let fixture = Fixture::accepting(&["new", "new", "new"]);
	let hosts = fixture.hosts();

	futures::executor::block_on(async {
		let previous = fixture.store_synced_host(fixture.peer).await.pairing_id;
		hosts.unpair(fixture.peer).await.unwrap();
		assert_inactive(hosts, previous).await;

		pair_and_check_fresh_sync(&fixture, previous).await;
	});
}

#[test]
fn a_new_encryption_key_starts_a_fresh_sync_on_the_same_account() {
	let fixture = Fixture::accepting(&["new", "new"]);

	futures::executor::block_on(async {
		let previous = fixture.store_synced_host(fixture.rekeyed_peer()).await.pairing_id;

		pair_and_check_fresh_sync(&fixture, previous).await;
	});
}

#[test]
fn the_same_peer_on_another_wallet_cannot_read_or_change_a_checkpoint() {
	let fixture = Fixture::accepting(&[]);
	let hosts = fixture.hosts();

	futures::executor::block_on(async {
		let first = fixture.store_host(ENTROPY, fixture.peer, 10).await.pairing_id;
		let other = fixture.store_host(OTHER_ENTROPY, fixture.peer, 10).await.pairing_id;
		hosts.advance_device_sync_checkpoint(first, 20).await.unwrap();
		fixture.activate_wallet(OTHER_ENTROPY).await;

		assert_inactive(hosts, first).await;
		assert_eq!(hosts.device_sync_checkpoint(other).await, Ok(DeviceSyncCheckpoint::default()));
	});
}
