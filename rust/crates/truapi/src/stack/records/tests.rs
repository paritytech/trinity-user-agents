use std::{collections::HashMap, sync::Mutex};

use parity_scale_codec::Encode;

use super::*;
use crate::{
	stack::{ReservedValuesPolicy, signed_pointer},
	test_support::{
		on_testnet, published_test_descriptor_at, redeployed_reserved_test_descriptor,
		reserved_test_descriptor, sign_test_descriptor, stored_test_record, without_bulletin,
	},
};

/// Core storage held in memory, as a browser host's might be.
#[derive(Default)]
struct MemoryCoreStorage(Mutex<HashMap<Vec<u8>, Vec<u8>>>);

#[async_trait::async_trait]
impl CoreStorage for MemoryCoreStorage {
	async fn read_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, GenericError> {
		Ok(self.0.lock().expect("storage mutex poisoned").get(&key.encode()).cloned())
	}

	async fn write_core_storage(
		&self,
		key: CoreStorageKey,
		value: Vec<u8>,
	) -> Result<(), GenericError> {
		self.0.lock().expect("storage mutex poisoned").insert(key.encode(), value);
		Ok(())
	}

	async fn clear_core_storage(&self, key: CoreStorageKey) -> Result<(), GenericError> {
		self.0.lock().expect("storage mutex poisoned").remove(&key.encode());
		Ok(())
	}
}

/// The record a reader stores for the test stack's descriptor at `sequence`.
fn record_at(sequence: u32) -> Vec<u8> {
	stored_test_record(&published_test_descriptor_at(sequence), 0)
}

/// The rules of a build that bundles the test stack at `sequence` 1.
fn bundled_rules() -> CopyRules {
	rules_of(&published_test_descriptor_at(1), ReservedValuesPolicy::default())
}

/// The rules of a build that bundles `bundled` under `reserved_values`.
fn rules_of(bundled: &serde_json::Value, reserved_values: ReservedValuesPolicy) -> CopyRules {
	let (link, bundled) = sign_test_descriptor(bundled);
	let pointer = signed_pointer(&link).expect("test link carries a key");
	CopyRules::new(pointer, &bundled, reserved_values).expect("bundled copy is valid")
}

/// Two runtimes can refresh at once while a host rebuilds its runtime. The
/// slower one must not put an older copy back in the browser's core storage,
/// or the next start would go back to chains that no longer exist.
#[test]
fn an_older_record_does_not_replace_a_newer_one_in_core_storage() {
	let rules = bundled_rules();
	let stack_id = rules.pointer().stack_id();
	let records = CoreStorageRecords::new(Arc::new(MemoryCoreStorage::default()));
	let write = |sequence| {
		let record = record_at(sequence);
		let check = ReplaceCheck::new(rules.clone(), &record);
		futures::executor::block_on(records.write_stack_record(&stack_id, record, check))
			.expect("memory storage writes");
	};
	let stored = || {
		futures::executor::block_on(records.read_stack_record(&stack_id))
			.expect("memory storage reads")
	};

	write(3);
	write(2);
	let after_an_older_one = stored();
	write(4);

	assert_eq!([after_an_older_one, stored()], [Some(record_at(3)), Some(record_at(4))]);
}

/// The core never starts from a record whose copy fails its rules, so that
/// record must not keep a copy the core took out of the store. A record that
/// passes still keeps an older copy out.
#[test]
fn only_a_record_whose_copy_passes_the_cores_rules_keeps_an_older_copy_out() {
	let check = ReplaceCheck::new(bundled_rules(), &record_at(3));
	let existing = [
		record_at(5),
		record_at(3),
		stored_test_record(&on_testnet(published_test_descriptor_at(5)), 0),
		stored_test_record(&without_bulletin(published_test_descriptor_at(5)), 0),
		b"not a record".to_vec(),
	];

	assert_eq!(existing.map(|existing| check.replaces(&existing)), [false, true, true, true, true]);
}

/// The core database on iOS and Android applies the same check, in one
/// transaction: a record on another TLD is replaced whatever its `sequence`,
/// and one the core can run keeps an older one out.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_core_database_replaces_an_ignored_record_and_keeps_a_newer_one_it_can_run() {
	let (_directory, db) = crate::store::open_temporary_core_db();
	let rules = bundled_rules();
	let stack_id = rules.pointer().stack_id();
	let write = |record: Vec<u8>| {
		let check = ReplaceCheck::new(rules.clone(), &record);
		futures::executor::block_on(db.write_stack_record(&stack_id, record, check))
			.expect("the database writes");
	};
	let stored = || {
		futures::executor::block_on(db.read_stack_record(&stack_id)).expect("the database reads")
	};

	write(stored_test_record(&on_testnet(published_test_descriptor_at(5)), 0));
	write(record_at(3));
	let over_an_ignored_one = stored();
	write(record_at(5));
	write(record_at(4));

	assert_eq!([over_an_ignored_one, stored()], [Some(record_at(3)), Some(record_at(5))]);
}

/// On a stack allowed reserved values the core also ignores a record that
/// changes a field the bundled copy pins, so that record keeps no copy out
/// either. The check follows the build's policy on what is pinned.
#[test]
fn a_record_that_changes_a_reserved_pin_keeps_no_copy_out() {
	let rules = rules_of(&reserved_test_descriptor(1), ReservedValuesPolicy::ALLOWED);
	let check = ReplaceCheck::new(rules, &stored_test_record(&reserved_test_descriptor(3), 0));
	let existing = [
		stored_test_record(&reserved_test_descriptor(5), 0),
		stored_test_record(&redeployed_reserved_test_descriptor(5), 0),
	];

	assert_eq!(existing.map(|existing| check.replaces(&existing)), [false, true]);
}

/// A stack without a key has no rollback protection, so its publisher may
/// lower `sequence`. Unless that copy replaced the stored one, the core would
/// never store the publisher's copy again.
#[test]
fn a_lower_unsigned_sequence_replaces_a_higher_one() {
	let unsigned = |sequence: u32| {
		let bytes = serde_json::to_vec(&published_test_descriptor_at(sequence)).unwrap();
		let pointer =
			trinity_stack::Pointer::from_link(&crate::test_support::test_stack_link(None)).unwrap();
		let served = trinity_stack::Served::Document { bytes: &bytes, etag: None };
		let record = trinity_stack::StackReader::new(trinity_stack::Refresh::Never)
			.fetched(&pointer, served, 0)
			.expect("the copy passes the descriptor rules")
			.stored
			.expect("a first copy is stored");
		(pointer, bytes, record)
	};
	let (pointer, first, older) = unsigned(5);
	let descriptor = trinity_stack::open(&first, &pointer)
		.expect("an unsigned copy opens")
		.descriptor;
	let rules = CopyRules::pinned_to(pointer, &descriptor, ReservedValuesPolicy::default());
	let (_, _, newer) = unsigned(6);

	assert!(
		ReplaceCheck::new(rules, &older).replaces(&newer),
		"a keyless record the sequence rule kept out would block every copy the publisher lowers"
	);
}
