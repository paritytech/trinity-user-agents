use parity_scale_codec::Encode;
use scale_info::{MetaType, PortableRegistry, Registry, TypeInfo};

use super::*;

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
