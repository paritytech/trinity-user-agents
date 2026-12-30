use super::{ENTROPY, Fixture, OTHER_ENTROPY};
use crate::{
	host_logic::root_entropy::RootEntropy,
	platform::PairedSsoPeer,
	runtime::paired_hosts::{
		DeviceSyncCheckpoint, DeviceSyncError, PairHostOutcome, PairedHosts, PairingId,
	},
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

#[test]
fn reconnecting_keeps_the_latest_offer_and_never_rewinds_acknowledged_progress() {
	use futures::{FutureExt, StreamExt};

	let fixture = Fixture::accepting(&["new", "new"]);
	let hosts = fixture.hosts();
	let mut changes = hosts.observe();

	futures::executor::block_on(async {
		let host = fixture.store_host(ENTROPY, fixture.peer(), 10).await;
		let id = host.pairing_id;
		let start = hosts.device_sync_checkpoint(id).await.unwrap();
		hosts.save_device_sync_offer(id, "first".to_string()).await.unwrap();
		hosts.advance_device_sync_checkpoint(id, 1_800_000_000_100).await.unwrap();
		let acknowledged = hosts.device_sync_checkpoint(id).await.unwrap();
		hosts.save_device_sync_offer(id, "second".to_string()).await.unwrap();
		hosts.advance_device_sync_checkpoint(id, 1_800_000_000_050).await.unwrap();
		let rescanned = hosts.pair(fixture.code()).await;

		assert_eq!(
			(
				start,
				acknowledged,
				rescanned,
				hosts.device_sync_checkpoint(id).await,
				changes.next().now_or_never()
			),
			(
				DeviceSyncCheckpoint::default(),
				DeviceSyncCheckpoint {
					outgoing_update_time: Some(1_800_000_000_100),
					last_sync_offer_id: Some("first".to_string()),
				},
				Ok(PairHostOutcome::AlreadyPaired { host }),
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
		let previous = fixture.store_synced_host(fixture.peer()).await.pairing_id;
		hosts.unpair(fixture.peer()).await.unwrap();
		assert_inactive(hosts, previous).await;
		let PairHostOutcome::Paired { host } = hosts.pair(fixture.code()).await.unwrap() else {
			panic!("the same keys must be able to pair again")
		};

		assert_inactive(hosts, previous).await;
		assert_eq!(
			hosts.device_sync_checkpoint(host.pairing_id).await,
			Ok(DeviceSyncCheckpoint::default())
		);
	});
}

#[test]
fn a_new_encryption_key_starts_a_fresh_sync_on_the_same_account() {
	let fixture = Fixture::accepting(&["new", "new"]);
	let hosts = fixture.hosts();
	let peer = PairedSsoPeer { encryption_public_key: [0x62; 32], ..fixture.peer() };

	futures::executor::block_on(async {
		let previous = fixture.store_synced_host(peer).await.pairing_id;
		let PairHostOutcome::Paired { host } = hosts.pair(fixture.code()).await.unwrap() else {
			panic!("a new encryption key must replace the pairing")
		};

		assert_inactive(hosts, previous).await;
		assert_eq!(
			hosts.device_sync_checkpoint(host.pairing_id).await,
			Ok(DeviceSyncCheckpoint::default())
		);
	});
}

#[test]
fn the_same_peer_on_another_wallet_cannot_read_or_change_a_checkpoint() {
	use crate::runtime::LocalActivation;

	let fixture = Fixture::accepting(&[]);
	let hosts = fixture.hosts();

	futures::executor::block_on(async {
		let first = fixture.store_host(ENTROPY, fixture.peer(), 10).await.pairing_id;
		let other = fixture.store_host(OTHER_ENTROPY, fixture.peer(), 10).await.pairing_id;
		hosts.advance_device_sync_checkpoint(first, 20).await.unwrap();
		fixture
			.signing_host
			.activate_local_session(RootEntropy::new(OTHER_ENTROPY))
			.await
			.unwrap();

		assert_inactive(hosts, first).await;
		assert_eq!(hosts.device_sync_checkpoint(other).await, Ok(DeviceSyncCheckpoint::default()));
	});
}
