use parity_scale_codec::Encode;
use scale_info::{MetaType, PortableRegistry, Registry, TypeInfo};
use subxt::storage::Address;

use super::{
	super::storage_entries::{
		account_entry, alias_state_entry, asset_account_entry, coin_entry, coin_lock_entry,
		instance_entry, unloaded_count_entry,
	},
	*,
};
use crate::{coinage::testing::decode_metadata, test_support::PEOPLE_METADATA_WITH_CLEAR};

/// Encodes `stored` as a runtime with its type would, and decodes it as `T`.
fn read_as<T: DecodeAsType>(
	stored: impl Encode + TypeInfo + 'static,
) -> Result<T, subxt::ext::scale_decode::Error> {
	let mut registry = Registry::new();
	let stored_type = registry.register_type(&meta_type_of(&stored));
	let types = PortableRegistry::from(registry);
	T::decode_as_type(&mut stored.encode().as_slice(), stored_type.id, &types)
}

fn meta_type_of<S: TypeInfo + 'static>(_: &S) -> MetaType {
	MetaType::new::<S>()
}

#[derive(Encode, TypeInfo)]
struct LockWithReason {
	reason: u8,
	until: u64,
}

#[derive(Encode, TypeInfo)]
struct LockWithRenamedEnd {
	reason: u8,
	ends_at: u64,
}

/// A lock that reads as no lock would let a payment take the coin, and the chain
/// refuses that payment. So a runtime that renames the field must fail the read.
#[test]
fn a_lock_without_a_known_end_fails_the_read() {
	let locked: StoredLock = read_as(LockWithReason { reason: 1, until: 70 }).unwrap();
	assert_eq!(locked.until, 70);

	let unknown = read_as::<StoredLock>(LockWithRenamedEnd { reason: 1, ends_at: 70 });
	assert!(unknown.is_err(), "the end of the lock is not known: {unknown:?}");
}

/// Decodes `stored` as the value of `entry` on the People chain, whose metadata
/// says which bytes belong to which field.
fn decode_people_value<Entry: Address>(
	entry: Entry,
	stored: &[u8],
) -> Result<Entry::Value, subxt::ext::scale_decode::Error> {
	let metadata = decode_metadata(PEOPLE_METADATA_WITH_CLEAR);
	let pallet = metadata.pallet_by_name(entry.pallet_name());
	let runtime_entry = pallet
		.and_then(|pallet| pallet.storage()?.entry_by_name(entry.entry_name()))
		.expect("the entry exists");
	Entry::Value::decode_as_type(&mut &stored[..], runtime_entry.value_ty(), metadata.types())
}

/// A field that the core names differently from the People runtime would fail
/// every read of the wallet's coins. Zero bytes are a legal value of each type.
#[test]
fn the_people_runtime_stores_every_field_the_layer_reads() {
	const ZEROS: [u8; 256] = [0; 256];
	let coin = decode_people_value(coin_entry(), &ZEROS);
	assert!(coin.is_ok(), "{:?}", coin.err());
	let lock = decode_people_value(coin_lock_entry(), &ZEROS);
	assert!(lock.is_ok(), "{:?}", lock.err());
	let instance = decode_people_value(instance_entry(), &ZEROS);
	assert!(instance.is_ok(), "{:?}", instance.err());
	let account = decode_people_value(account_entry(), &ZEROS);
	assert!(account.is_ok(), "{:?}", account.err());
	let holding = decode_people_value(asset_account_entry(), &ZEROS);
	assert!(holding.is_ok(), "{:?}", holding.err());
	let count = decode_people_value(unloaded_count_entry(), &ZEROS);
	assert!(count.is_ok(), "{:?}", count.err());
}

#[test]
fn both_states_of_an_alias_are_read_from_the_people_runtime() {
	let state = |variant: u8| {
		let stored = [&[variant][..], &[0; 64]].concat();
		decode_people_value(alias_state_entry(), &stored).map(AliasState::from)
	};

	let states = [state(0).expect("a known state"), state(1).expect("a known state")];

	assert!(states.contains(&AliasState::Locked(0)), "{states:?}");
	assert!(states.contains(&AliasState::Unloaded), "{states:?}");
}
