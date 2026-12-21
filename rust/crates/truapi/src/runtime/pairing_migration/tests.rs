use std::sync::Arc;

use schnorrkel::{ExpansionMode, MiniSecretKey};
use serde_json::json;

use super::*;
use crate::{
	Spawner,
	host_logic::session::decode_persisted_session,
	platform::{AuthState, CoreStorage},
	runtime::{
		ProductRuntimeHost,
		allowances::{AllowanceResource, read_allowance_key},
	},
	test_support::{MemoryCoreStorage, StubPlatform, dot_test_stack, paseo_test_stack},
};

// Captured from a synthetic legacy V2 handshake and its canonical export, with
// different root/statement accounts and independent SSO/device encryption keys.
const DEVICE: &[u8] = include_bytes!("fixtures/desktop-v2-device.scale");
const LEGACY: &[u8] = include_bytes!("fixtures/desktop-v2-session.scale");
const CANONICAL: &[u8] = include_bytes!("fixtures/desktop-v2-canonical.scale");

fn peer() -> [u8; 32] {
	hex::decode("c4754a07ba764637b83416b7c2833a421e9e88513f7f3d0b795afe69f1859126")
		.unwrap()
		.try_into()
		.unwrap()
}

fn pairing<'a>(session: &'a [u8], slots: Option<LegacyBulletinSlots<'a>>) -> LegacyPairing<'a> {
	LegacyPairing {
		source_chains: source_chains(),
		device: DEVICE,
		session: Some(LegacyPairedSession {
			bytes: session,
			expected_peer_identity: peer(),
			bulletin_slots: slots,
		}),
	}
}

fn source_chains() -> [[u8; 32]; 3] {
	let stack = dot_test_stack();
	let chains = stack.chains();
	[chains.asset_hub, chains.people, chains.bulletin]
}

#[test]
fn stages_a_legacy_session_without_changing_the_authenticated_channels() {
	let stack = dot_test_stack();
	let mut records = stage_legacy_pairing(&stack, pairing(LEGACY, None)).unwrap();
	let record = records.pop().unwrap();
	assert!(records.is_empty());
	assert_eq!(record.key, CoreStorageKey::AuthSession);
	assert_eq!(
		decode_persisted_session(&record.value).unwrap(),
		decode_persisted_session(CANONICAL).unwrap()
	);

	let platform = Arc::new(StubPlatform {
		core_storage_override: Some(Arc::new(MemoryCoreStorage::default())),
		..Default::default()
	});
	let (_host, pairing_host) =
		ProductRuntimeHost::new_compat_with_pairing(platform.clone(), Spawner::for_test());
	let session = pairing_host.session();
	futures::executor::block_on(async {
		assert!(session.export_active_session().is_none());
		platform.write_core_storage(record.key, record.value.to_vec()).await.unwrap();
		session.activate_stored_session().await.unwrap();
		let active = session.export_active_session().unwrap();
		assert_eq!(
			decode_persisted_session(&active).unwrap(),
			decode_persisted_session(CANONICAL).unwrap()
		);
		assert!(matches!(
			platform.auth_states.lock().unwrap().last(),
			Some(AuthState::Connected(_))
		));
		session.reset_session_state().await;
		assert!(session.activate_stored_session().await.is_err());
		assert!(session.export_active_session().is_none());
		assert_eq!(platform.auth_states.lock().unwrap().last(), Some(&AuthState::Disconnected));
	});
}

#[test]
fn stages_only_the_device_when_no_session_was_present() {
	let records = stage_legacy_pairing(
		&dot_test_stack(),
		LegacyPairing { source_chains: source_chains(), device: DEVICE, session: None },
	)
	.unwrap();
	assert_eq!(records.len(), 1);
	assert_eq!(records[0].key, CoreStorageKey::PairingDeviceIdentity);
	assert!(records[0].value.as_slice() == DEVICE);
}

#[test]
fn rejects_a_different_peer_device_and_corrupt_channels() {
	let stack = dot_test_stack();
	let mut wrong_peer = pairing(LEGACY, None);
	wrong_peer.session.as_mut().unwrap().expected_peer_identity = [0xa1; 32];
	assert!(matches!(
		stage_legacy_pairing(&stack, wrong_peer),
		Err(PairingMigrationError::WrongPeer)
	));
	let mut device = DEVICE.to_vec();
	device[159] ^= 1;
	let wrong_device = LegacyPairing { device: &device, ..pairing(LEGACY, None) };
	assert!(matches!(
		stage_legacy_pairing(&stack, wrong_device),
		Err(PairingMigrationError::LegacyEncoding(_))
	));

	let mut legacy = LEGACY.to_vec();
	legacy[481] ^= 1;
	assert!(stage_legacy_pairing(&stack, pairing(&legacy, None)).is_err());
	legacy[481] ^= 1;
	legacy[321] = 1;
	assert!(stage_legacy_pairing(&stack, pairing(&legacy, None)).is_err());
	legacy[321] = 0;
	legacy.push(0);
	assert!(stage_legacy_pairing(&stack, pairing(&legacy, None)).is_err());
}

#[test]
fn stages_bulletin_for_its_source_and_stack_only() {
	let stack = dot_test_stack();
	let key = MiniSecretKey::from_bytes(&[0xa9; 32])
		.unwrap()
		.expand(ExpansionMode::Ed25519)
		.to_bytes();
	let encoded = hex::encode(key);
	let slots = json!({"example.dot": format!("0x{encoded}")}).to_string();
	let source = |digest| {
		Some(LegacyBulletinSlots { bytes: slots.as_bytes(), source_session_digest: digest })
	};
	let digest = blake2_256(LEGACY);
	assert!(matches!(
		stage_legacy_pairing(&stack, pairing(LEGACY, source([9; 32]))),
		Err(PairingMigrationError::WrongSlotSource)
	));
	assert!(stage_legacy_pairing(&paseo_test_stack(), pairing(LEGACY, source(digest))).is_err());
	let storage = MemoryCoreStorage::default();
	let canonical = decode_persisted_session(CANONICAL).unwrap();
	let product: ProductId = "example.dot".parse().unwrap();
	futures::executor::block_on(async {
		for record in stage_legacy_pairing(&stack, pairing(LEGACY, source(digest))).unwrap() {
			storage.write_core_storage(record.key, record.value.to_vec()).await.unwrap();
		}
		assert!(
			read_allowance_key(
				&storage,
				&stack.run(),
				&canonical,
				&product,
				AllowanceResource::Bulletin
			)
			.await
			.unwrap()
			.is_some_and(|saved| saved == key)
		);
		assert!(
			read_allowance_key(
				&storage,
				&stack.run(),
				&canonical,
				&product,
				AllowanceResource::StatementStore
			)
			.await
			.unwrap()
			.is_none()
		);
	});
}
