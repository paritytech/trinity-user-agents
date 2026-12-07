use std::sync::{Arc, atomic::Ordering};

use futures::executor::block_on;
use trinity_stack::{Pointer, Refresh, Served, StackReader};

use super::*;
use crate::{
	native::{
		CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY, NativeRuntimeConfigError,
		NativeTrUApiHostRuntime, events::NativeEventBus,
		platform::CallbackPlatform,
		tests::{EventCallbacks, native_host_runtime_config},
	},
	platform::CoreStorageKey,
	runtime::profile::{Disclosure, ProfileOwner, ReceivedReference, read_disclosure_state},
	seity_storage_migration::migrate_core_storage_map,
	test_support::{TEST_STACK_PEOPLE, published_test_descriptor},
};

const OWNER: ProfileOwner = ProfileOwner { root_public_key: [4; 32], genesis_hash: [6; 32] };

fn legacy_disclosure_key() -> Vec<u8> {
	(17u8, OWNER.root_public_key, OWNER.genesis_hash).encode()
}

#[test]
fn startup_moves_legacy_profile_records_and_preserves_disclosure_state() {
	let callbacks = Arc::new(EventCallbacks::new());
	let disclosure = Disclosure {
		product_id: "seity.paseo".into(),
		reference: "profile-reference".into(),
		revision: 9,
		all_chat_apps: false,
		app_products: vec!["echat.paseo".into()],
		contacts: vec![[7; 32]],
	};
	let raw_disclosure = ([0xff, b'P', b'D', 2], 9u64, Some(&disclosure)).encode();
	let received = ReceivedReference {
		peer_identity: [7; 32],
		discloser_product_id: "seity.paseo".into(),
		timestamp: 12,
		reference: None,
	};
	let legacy_received = (18u8, OWNER.root_public_key, OWNER.genesis_hash, "echat.paseo").encode();
	let new_received = CoreStorageKey::ProfileReferencesReceived {
		root_public_key: OWNER.root_public_key,
		genesis_hash: OWNER.genesis_hash,
		product_id: "echat.paseo".parse().unwrap(),
	}
	.encode();
	let legacy_personal = (19u8, OWNER.root_public_key, OWNER.genesis_hash).encode();
	let new_personal = CoreStorageKey::ProfilePersonalReferencesReceived {
		root_public_key: OWNER.root_public_key,
		genesis_hash: OWNER.genesis_hash,
	}
	.encode();
	let raw_received = (0u8, vec![&received]).encode();
	let raw_personal = (1u8, vec![(received, 4u64)]).encode();
	callbacks.core_storage.lock().unwrap().extend([
		(legacy_disclosure_key(), raw_disclosure.clone()),
		(legacy_received.clone(), raw_received.clone()),
		(legacy_personal.clone(), raw_personal.clone()),
	]);
	let _runtime = NativeTrUApiHostRuntime::with_runtime_config(
		callbacks.clone(), native_host_runtime_config(),
	).unwrap();
	let events = Arc::new(NativeEventBus::default());
	let platform = CallbackPlatform {
		callbacks: callbacks.clone(),
		permission_callbacks: callbacks.clone(),
		storage_events: events.clone(),
		events,
		permission_tld: "paseo".into(),
	};
	assert_eq!(block_on(read_disclosure_state(&platform, OWNER)).unwrap(), (9, Some(disclosure)));
	let storage = callbacks.core_storage.lock().unwrap();
	for old in [legacy_disclosure_key(), legacy_received, legacy_personal] {
		assert!(!storage.contains_key(&old));
	}
	assert_eq!(storage[&OWNER.disclosure_key().encode()], raw_disclosure);
	assert_eq!(storage[&new_received], raw_received);
	assert_eq!(storage[&new_personal], raw_personal);
	assert_eq!(storage[MARKER], COMPLETE);
}

#[test]
fn genuine_stack_record_at_the_same_key_length_is_untouched() {
	let pointer = Pointer::new(&format!("https://example.com/{}", "x".repeat(43)), None).unwrap();
	let key = CoreStorageKey::StackRecord { stack_id: pointer.stack_id() }.encode();
	// A key-length-only sweep would delete this genuine record.
	assert_eq!(key.len(), legacy_disclosure_key().len());
	let descriptor = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let bytes = serde_json::to_vec(&descriptor).unwrap();
	let record = StackReader::new(Refresh::Never)
		.fetched(&pointer, Served::Document { bytes: &bytes, etag: None }, 0)
		.unwrap()
		.stored
		.unwrap();
	let callbacks = EventCallbacks::new();
	callbacks.core_storage.lock().unwrap().insert(key.clone(), record.clone());
	block_on(migrate(&callbacks)).unwrap();
	let storage = callbacks.core_storage.lock().unwrap();
	assert_eq!(storage[&key], record);
	assert_eq!(storage.len(), 2);
}

#[test]
fn completed_marker_prevents_a_second_sweep() {
	let callbacks = EventCallbacks::new();
	block_on(migrate(&callbacks)).unwrap();
	callbacks.core_storage_keys_failure.store(true, Ordering::SeqCst);
	block_on(migrate(&callbacks)).unwrap();
}

#[test]
fn storage_errors_refuse_startup_without_removing_the_legacy_row_or_marking_complete() {
	let old = legacy_disclosure_key();
	let value = ("seity.paseo", "profile-reference").encode();
	for fail_listing in [true, false] {
		let callbacks = Arc::new(EventCallbacks::new());
		let initial = std::collections::HashMap::from([
			(old.clone(), value.clone()),
			(CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY.to_vec(), vec![1]),
		]);
		*callbacks.core_storage.lock().unwrap() = initial.clone();
		callbacks.core_storage_keys_failure.store(fail_listing, Ordering::SeqCst);
		callbacks.core_storage_write_failure.store(!fail_listing, Ordering::SeqCst);
		let result =
			NativeTrUApiHostRuntime::with_runtime_config(callbacks.clone(), native_host_runtime_config());
		assert!(matches!(result, Err(NativeRuntimeConfigError::RuntimeUnavailable { reason })
			if reason.starts_with("could not migrate Seity profile storage:")));
		let storage = callbacks.core_storage.lock().unwrap();
		assert_eq!(*storage, initial);
	}
}

#[test]
fn interrupted_copy_resumes_without_overwriting_a_conflicting_destination() {
	let old = legacy_disclosure_key();
	let new = OWNER.disclosure_key().encode();
	let value = ("seity.paseo", "profile-reference", 19u64).encode();
	let conflict = ("seity.paseo", "different-reference", 20u64).encode();
	let callbacks = EventCallbacks::new();
	callbacks.core_storage.lock().unwrap().extend([
		(old.clone(), value.clone()),
		(new.clone(), conflict.clone()),
	]);
	assert!(block_on(migrate(&callbacks)).is_err());
	{
		let mut storage = callbacks.core_storage.lock().unwrap();
		assert_eq!(storage[&old], value);
		assert_eq!(storage[&new], conflict);
		assert!(!storage.contains_key(MARKER));
		storage.insert(new.clone(), value.clone());
	}
	block_on(migrate(&callbacks)).unwrap();
	let storage = callbacks.core_storage.lock().unwrap();
	assert!(!storage.contains_key(&old));
	assert_eq!(storage[&new], value);
	assert_eq!(storage[MARKER], COMPLETE);
}

#[test]
fn cli_migration_preserves_the_store_on_invalid_legacy_bytes() {
	let mut malformed = legacy_disclosure_key();
	malformed[1] ^= 1;
	let mut storage = std::collections::HashMap::from([
		(legacy_disclosure_key(), ("seity.paseo", "profile-reference").encode()),
		(malformed, vec![0xff, b'P', b'D', 2]),
	]);
	let original = storage.clone();
	assert!(migrate_core_storage_map(&mut storage).is_err());
	assert_eq!(storage, original);
}
