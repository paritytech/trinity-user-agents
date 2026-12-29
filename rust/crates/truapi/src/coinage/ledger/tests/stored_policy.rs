//! The stored policy, and what happens when it cannot be used.

use super::*;
use crate::coinage::PolicyValues;

/// Replaces the stored policy with `encoded`, which may be no policy.
fn store_policy_bytes(db: &Db, encoded: Vec<u8>) {
	block_on(db.write(move |tx| {
		tx.execute("UPDATE coinage_setting SET value = ?1 WHERE name = 'policy'", [encoded])?;
		Ok::<_, DbError>(())
	}))
	.unwrap();
}

/// A policy whose setting is not known must not pass for one that spends
/// held-back value without asking.
#[test]
fn a_stored_policy_with_an_unknown_setting_is_an_error() {
	let db = ledger();
	let mut stored = PrivacyPolicy::fastest().encode();
	let held_back_for_products = stored.len() - 2;
	stored[held_back_for_products] = 3;
	store_policy_bytes(&db, stored);

	let read = block_on(db.read(snapshot));

	assert!(read.is_err(), "the setting 3 is not known: {read:?}");
}

/// The bytes decode, but a share above 100 percent would let the sweep make the
/// whole balance unavailable. Such a policy must not come back from the store.
#[test]
fn a_stored_policy_that_could_not_be_built_is_an_error() {
	let db = ledger();
	let values = PolicyValues { max_unavailable_share: 101, ..balanced().values().clone() };
	store_policy_bytes(&db, values.encode());

	let read = block_on(db.read(snapshot));

	assert!(read.is_err(), "a share of 101 percent is not legal: {read:?}");
}
