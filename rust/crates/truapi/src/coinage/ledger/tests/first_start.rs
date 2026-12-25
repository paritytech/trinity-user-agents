//! The first start of the layer on a store, and what a purse backup brings back.

use super::*;
use crate::coinage::PolicyValues;

/// When [`first_start`] runs, in Unix seconds.
const FIRST_START: u64 = 50;

/// Starts the layer on `db`, with the purse backup `backup` if there is one.
fn first_start(
	db: &Db,
	policy: PrivacyPolicy,
	backup: Option<Vec<u8>>,
) -> Result<(), UndecodableBackup> {
	let start =
		db.write(move |tx| initialize_on_first_start(tx, &policy, backup.as_deref(), FIRST_START));
	block_on(start).unwrap()
}

#[test]
fn the_policy_and_the_purse_backup_round_trip() {
	let db = ledger();
	assert_eq!(view(&db).policy(), &balanced());
	block_on(db.write(|tx| set_policy(tx, &most_private()))).unwrap();
	assert_eq!(view(&db).policy(), &most_private());
	block_on(db.write(|tx| create_purse(tx, "tickets".into(), b"product".to_vec(), 7).map(|_| ())))
		.unwrap();
	let backup = block_on(db.read(purse_backup)).unwrap();
	let restored = open_memory_core_db();
	first_start(&restored, PrivacyPolicy::fastest(), Some(backup)).unwrap();
	let purse = view(&restored).purse(PurseId(0)).cloned().unwrap();
	assert_eq!(purse.name, "tickets");
	assert_eq!(purse.tag, b"product");
	let next =
		block_on(restored.write(|tx| create_purse(tx, "next".into(), Vec::new(), 8))).unwrap();
	assert_eq!(next, PurseId(1), "allocation continues past every restored identifier");
	let refused = first_start(&open_memory_core_db(), PrivacyPolicy::fastest(), Some(vec![0xff]));
	assert_eq!(refused, Err(UndecodableBackup));
}

/// The new store has no operation that would finish the deletion. A purse that
/// came back in deletion could never be spent from, drained or deleted again.
#[test]
fn a_purse_in_deletion_comes_back_open_from_its_backup() {
	let db = ledger();
	let purse = block_on(db.write(|tx| create_purse(tx, "tickets".into(), Vec::new(), 7))).unwrap();
	block_on(db.write(move |tx| begin_delete(tx, purse, PurseId::MAIN)))
		.unwrap()
		.unwrap();
	let backup = block_on(db.read(purse_backup)).unwrap();

	let restored = open_memory_core_db();
	first_start(&restored, PrivacyPolicy::fastest(), Some(backup)).unwrap();

	let state = view(&restored).purse(purse).map(|record| record.state);
	assert_eq!(state, Some(PurseState::Open));
}

/// A backup outlives the store, and a later version of the core has to read it.
#[test]
fn a_purse_backup_keeps_its_bytes() {
	let tickets = PurseRecord {
		id: PurseId(3),
		name: "tickets".into(),
		created: 7,
		tag: b"product".to_vec(),
		state: PurseState::Closed { drained_into: PurseId::MAIN },
	};
	let backup = vec![tickets.clone(), PurseRecord { state: PurseState::Open, ..tickets }].encode();
	let (id, name) = ("03000000", "1c7469636b657473");
	let (created, tag) = ("0700000000000000", "1c70726f64756374");
	let fields = format!("{id}{name}{created}{tag}");
	assert_eq!(hex::encode(backup), format!("08{fields}02ffffffff{fields}00"));
}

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

/// The core stores the installation id before coinage starts. If the id
/// decided whether the first start still has to run, nothing would ever
/// restore the purse backup.
#[test]
fn the_first_start_stores_policy_and_backup_when_the_id_exists() {
	let db = open_memory_core_db();
	block_on(db.write(|tx| load_or_create_installation(tx, INSTALLATION, 0))).unwrap();
	let tickets = PurseRecord { id: PurseId(3), name: "tickets".into(), ..PurseRecord::main(7) };
	assert!(!block_on(db.read(has_started)).unwrap());

	first_start(&db, most_private(), Some(vec![tickets.clone()].encode())).unwrap();
	let started = view(&db);
	assert_eq!(started.policy(), &most_private());
	assert_eq!(started.purse(PurseId(3)), Some(&tickets));
	assert_eq!(started.purse(PurseId::MAIN), Some(&PurseRecord::main(FIRST_START)));
	assert!(block_on(db.read(has_started)).unwrap());

	first_start(&db, balanced(), None).unwrap();
	assert_eq!(view(&db).policy(), &most_private(), "a later start keeps the stored policy");
}
