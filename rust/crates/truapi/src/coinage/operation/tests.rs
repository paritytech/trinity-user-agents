use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{Asset, Exponent, ledger::snapshot, testing::INSTALLATION},
	store::{Db, open_memory_core_db},
};

fn key(id: u8) -> OpKey {
	OpKey { scope: b"product".to_vec(), id: [id; 32] }
}

fn begin_on(
	db: &Db,
	key: OpKey,
	kind: OpKind,
	arguments: &'static [u8],
) -> Result<Begun, OperationError> {
	block_on(db.write_interactive(move |tx| begin(tx, &key, kind, arguments)))
}

fn cancel_on(db: &Db, key: OpKey) -> Result<(), OperationError> {
	block_on(db.write_interactive(move |tx| request_cancel(tx, &key)))
}

fn stored(db: &Db, key: &OpKey) -> OperationRecord {
	block_on(db.read(snapshot)).unwrap().operation(key).cloned().unwrap()
}

#[test]
fn a_repeated_begin_joins_and_a_different_one_is_refused() {
	let db = open_memory_core_db();
	std::assert_matches!(begin_on(&db, key(1), OpKind::Rebalance, b"args"), Ok(Begun::New));
	std::assert_matches!(begin_on(&db, key(1), OpKind::Rebalance, b"args"), Ok(Begun::Existing));
	std::assert_matches!(
		begin_on(&db, key(1), OpKind::Rebalance, b"other"),
		Err(OperationError::KeyReused)
	);
	std::assert_matches!(
		begin_on(&db, key(1), OpKind::Offload, b"args"),
		Err(OperationError::KeyReused)
	);
	let other_scope = OpKey { scope: b"another".to_vec(), id: [1; 32] };
	std::assert_matches!(begin_on(&db, other_scope, OpKind::Offload, b"args"), Ok(Begun::New));
}

#[test]
fn cancellation_is_refused_for_an_export_and_the_layers_own_operations() {
	let db = open_memory_core_db();
	std::assert_matches!(cancel_on(&db, key(1)), Err(OperationError::UnknownOperation));
	begin_on(&db, key(1), OpKind::Offload, b"").unwrap();
	begin_on(&db, key(2), OpKind::Export, b"").unwrap();
	begin_on(&db, OpKey::own([3; 32]), OpKind::Rescue, b"").unwrap();
	std::assert_matches!(cancel_on(&db, key(1)), Ok(()));
	assert!(stored(&db, &key(1)).cancel_requested);
	std::assert_matches!(cancel_on(&db, key(2)), Err(OperationError::NotCancellable));
	std::assert_matches!(cancel_on(&db, OpKey::own([3; 32])), Err(OperationError::NotCancellable));
}

/// The deadline of a repeated top-up lies later. As an argument it would make the
/// repeated call a different top-up.
#[test]
fn a_top_up_stores_its_deadline_apart_from_its_arguments() {
	let db = open_memory_core_db();
	begin_on(&db, key(1), OpKind::TopUp, b"args").unwrap();
	assert_eq!(stored(&db, &key(1)).deadline, None);
	block_on(db.write(|tx| record_deadline(tx, &key(1), 500))).unwrap();
	assert_eq!(stored(&db, &key(1)).deadline, Some(500));
	assert_eq!(stored(&db, &key(1)).arguments, b"args");
}

#[test]
fn an_offload_stores_its_wait_and_its_end() {
	let db = open_memory_core_db();
	begin_on(&db, key(1), OpKind::Offload, b"").unwrap();
	block_on(db.write(|tx| record_step_wait(tx, &key(1), StepWait::Until(500)))).unwrap();
	assert_eq!(stored(&db, &key(1)).step_wait, Some(StepWait::Until(500)));
	block_on(db.write(|tx| record_step_wait(tx, &key(1), StepWait::NextRun))).unwrap();
	assert_eq!(stored(&db, &key(1)).step_wait, Some(StepWait::NextRun));
	block_on(db.write(|tx| clear_step_wait(tx, &key(1)))).unwrap();
	assert_eq!(stored(&db, &key(1)).step_wait, None);
	block_on(db.write(|tx| record_end(tx, &key(1), OperationEnd::Done))).unwrap();
	assert_eq!(stored(&db, &key(1)).end, Some(OperationEnd::Done));
}

#[test]
fn a_release_is_recorded() {
	let db = open_memory_core_db();
	begin_on(&db, key(4), OpKind::Export, b"").unwrap();
	block_on(db.write(|tx| record_release(tx, &key(4)))).unwrap();
	assert!(stored(&db, &key(4)).released);
}

/// A repeated export call returns the same coins from the record. Without them, it
/// would hand out other coins for the same payment.
#[test]
fn an_export_stores_the_coins_it_hands_out() {
	let db = open_memory_core_db();
	begin_on(&db, key(5), OpKind::Export, b"").unwrap();
	begin_on(&db, key(6), OpKind::Export, b"").unwrap();
	let coin = |index| AssetRecord {
		asset: Asset::Coin { purse: PurseId::MAIN, installation: INSTALLATION, index },
		exponent: Exponent::new(3).unwrap(),
	};
	let coins = vec![coin(0), coin(1)];
	let handed_out = coins.clone();

	block_on(db.write(move |tx| record_exported(tx, &key(5), &handed_out))).unwrap();

	assert_eq!(stored(&db, &key(5)).exported, coins);
	assert_eq!(stored(&db, &key(6)).exported, []);
}

#[test]
fn the_group_is_stable_and_separates_scopes() {
	assert_eq!(key(1).group(), key(1).group());
	assert_ne!(key(1).group(), OpKey::own([1; 32]).group());
	assert!(key(1).group().as_str().starts_with("coinage-op:"));
}
