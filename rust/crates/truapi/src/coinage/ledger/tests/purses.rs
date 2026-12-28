//! The purses: how they get their identifiers and how their state moves.

use std::time::{SystemTime, UNIX_EPOCH};

use super::*;
use crate::store::open_memory_core_db;

fn new_purse(db: &Db, name: &'static str) -> PurseId {
	block_on(db.write(move |tx| create_purse(tx, name.into(), Vec::new(), 0))).unwrap()
}

fn delete(db: &Db, purse: PurseId, into: PurseId) -> Result<(), PurseDeletionError> {
	block_on(db.write_interactive(move |tx| begin_delete(tx, purse, into)))
}

fn close(db: &Db, purse: PurseId) {
	block_on(db.write(move |tx| close_purse(tx, purse))).unwrap();
}

fn unix_time() -> u64 {
	SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

/// Nothing runs once to prepare the ledger, so everything a payment needs has to be
/// there as soon as the tables are.
#[test]
fn a_new_database_has_an_open_main_purse_and_the_fastest_policy() {
	let before = unix_time();
	let ledger = view(&open_memory_core_db());
	let after = unix_time();

	assert_eq!(ledger.policy(), &PrivacyPolicy::fastest());
	assert_eq!(ledger.purses().count(), 1);
	let main = ledger.purse(PurseId::MAIN).cloned().unwrap();
	assert!((before..=after).contains(&main.created), "it was created at {}", main.created);
	let expected = PurseRecord {
		id: PurseId::MAIN,
		name: String::new(),
		created: main.created,
		tag: Vec::new(),
		state: PurseState::Open,
	};
	assert_eq!(main, expected);
}

#[test]
fn product_purses_count_up() {
	let db = ledger();
	let first = block_on(db.write(|tx| create_purse(tx, "a".into(), vec![1], 10))).unwrap();
	let second = block_on(db.write(|tx| create_purse(tx, "b".into(), vec![2], 11))).unwrap();
	assert_eq!(first, PurseId(0));
	assert_eq!(second, PurseId(1));
	let record = view(&db).purse(second).cloned().unwrap();
	let expected = PurseRecord {
		id: second,
		name: "b".into(),
		created: 11,
		tag: vec![2],
		state: PurseState::Open,
	};
	assert_eq!(record, expected);
}

/// With the identifier of a closed purse, a new purse would derive the keys that
/// the closed one has used.
#[test]
fn a_purse_created_after_the_last_one_was_closed_gets_a_new_identifier() {
	let db = ledger();
	let closed = new_purse(&db, "closed");
	delete(&db, closed, PurseId::MAIN).unwrap();
	close(&db, closed);

	let next = new_purse(&db, "next");

	assert_ne!(next, closed);
	assert_eq!(view(&db).resolve_purse(closed), PurseId::MAIN);
}

#[test]
fn a_purse_state_only_moves_forward_and_resolves_to_an_open_purse() {
	let db = ledger();
	let (a, b) = (new_purse(&db, "a"), new_purse(&db, "b"));
	std::assert_matches!(delete(&db, PurseId::MAIN, a), Err(PurseDeletionError::MainPurse));
	std::assert_matches!(delete(&db, a, a), Err(PurseDeletionError::PurseNotFound));
	std::assert_matches!(delete(&db, a, PurseId(99)), Err(PurseDeletionError::PurseNotFound));
	std::assert_matches!(delete(&db, a, b), Ok(()));
	std::assert_matches!(delete(&db, a, b), Err(PurseDeletionError::DeletionOpen));
	std::assert_matches!(
		delete(&db, b, a),
		Err(PurseDeletionError::PurseNotFound),
		"a deleting purse is no target"
	);
	close(&db, a);
	std::assert_matches!(
		delete(&db, a, b),
		Err(PurseDeletionError::PurseNotFound),
		"a closed purse never reopens"
	);
	std::assert_matches!(delete(&db, b, PurseId::MAIN), Ok(()));
	let snapshot = view(&db);
	assert_eq!(
		snapshot.purse(a).map(|purse| purse.state),
		Some(PurseState::Closed { drained_into: b })
	);
	assert_eq!(snapshot.resolve_purse(a), PurseId::MAIN);
	assert_eq!(snapshot.resolve_purse(PurseId::MAIN), PurseId::MAIN);
}

/// A purse that nobody deletes must keep taking deposits, also when a deletion that
/// ended is closed twice.
#[test]
fn closing_an_open_purse_changes_nothing() {
	let db = ledger();
	let open = new_purse(&db, "open");
	close(&db, open);
	assert_eq!(view(&db).purse(open).map(|purse| purse.state), Some(PurseState::Open));
}
