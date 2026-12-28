use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		Exponent, PrivacyPolicy, PurseId,
		ledger::{
			AssetKind, Disclosure, MarkError, allocate, commit_marks, mark_disclosed, snapshot,
		},
		namespace::coin_key,
		testing::{INSTALLATION, register_rows, set_status, store_with_policy, unbuilt_engine},
	},
	durable::DurableTxStatus,
	store::Db,
};

fn ledger() -> Db {
	store_with_policy(PrivacyPolicy::fastest())
}

fn coins(db: &Db, count: usize) -> Vec<Asset> {
	let outputs = vec![Exponent::new(0); count];
	block_on(db.write(move |tx| allocate(tx, PurseId::MAIN, AssetKind::Coin, &outputs))).unwrap()
}

/// Marks `coin` as an export does before it hands out the secret.
fn mark(db: &Db, coin: Asset) -> Result<(), MarkError> {
	block_on(db.write_interactive(move |tx| mark_disclosed(tx, &[coin])))
}

fn op(id: u8) -> OpKey {
	OpKey { scope: b"product".to_vec(), id: [id; 32] }
}

fn spend(inputs: &[Asset], outputs: &[Asset]) -> RecordAssets {
	RecordAssets { inputs: inputs.to_vec(), outputs: outputs.to_vec() }
}

#[test]
fn an_input_is_held_by_at_most_one_transaction_that_has_not_failed() {
	let db = ledger();
	let engine = unbuilt_engine(db.clone());
	let assets = coins(&db, 3);
	let first = register_rows(
		&engine,
		&op(1),
		Admission::Ordinary,
		vec![spend(&assets[..1], &assets[1..2])],
	)
	.unwrap();
	let again = register_rows(
		&engine,
		&op(2),
		Admission::Ordinary,
		vec![spend(&assets[..1], &assets[2..3])],
	);
	std::assert_matches!(again, Err(RegisterError::InputTaken(asset)) if asset == assets[0]);
	set_status(&db, first[0], "FINALIZED_SUCCESS", None);
	let after_success = register_rows(
		&engine,
		&op(2),
		Admission::Ordinary,
		vec![spend(&assets[..1], &assets[2..3])],
	);
	std::assert_matches!(
		after_success,
		Err(RegisterError::InputTaken(asset)) if asset == assets[0],
		"a spent input stays held"
	);
	set_status(&db, first[0], "FAILURE", Some("REJECTED"));
	assert!(
		register_rows(
			&engine,
			&op(2),
			Admission::Ordinary,
			vec![spend(&assets[..1], &assets[2..3])]
		)
		.is_ok()
	);
}

#[test]
fn a_refused_registration_writes_nothing() {
	let db = ledger();
	let engine = unbuilt_engine(db.clone());
	let assets = coins(&db, 3);
	let refused = register_rows(
		&engine,
		&op(1),
		Admission::Ordinary,
		vec![spend(&assets[..1], &assets[1..2]), spend(&assets[..1], &assets[2..3])],
	);
	std::assert_matches!(refused, Err(RegisterError::InputTaken(asset)) if asset == assets[0]);
	let view = block_on(db.read(snapshot)).unwrap();
	assert_eq!(view.registrations().records().count(), 0);
	assert!(block_on(engine.group(&coinage_domain(), &op(1).group())).unwrap().is_empty());
}

#[test]
fn every_output_is_fresh() {
	let db = ledger();
	let engine = unbuilt_engine(db.clone());
	let assets = coins(&db, 3);
	register_rows(&engine, &op(1), Admission::Ordinary, vec![spend(&assets[..1], &assets[1..2])])
		.unwrap();
	let twice = register_rows(
		&engine,
		&op(2),
		Admission::Ordinary,
		vec![spend(&assets[2..3], &assets[1..2])],
	);
	std::assert_matches!(twice, Err(RegisterError::OutputNotFresh(asset)) if asset == assets[1]);
	let within_one_request = vec![spend(&assets[2..3], &assets[..1]), spend(&[], &assets[..1])];
	let repeated = register_rows(&engine, &op(2), Admission::Ordinary, within_one_request);
	std::assert_matches!(repeated, Err(RegisterError::OutputNotFresh(asset)) if asset == assets[0]);
	let peer = Asset::PeerCoin([1; 32]);
	let peer_output =
		register_rows(&engine, &op(2), Admission::Ordinary, vec![spend(&assets[2..3], &[peer])]);
	std::assert_matches!(peer_output, Err(RegisterError::OutputNotFresh(asset)) if asset == peer);
}

#[test]
fn a_disclosed_input_is_taken_only_by_a_reclaim() {
	let db = ledger();
	let engine = unbuilt_engine(db.clone());
	let assets = coins(&db, 3);
	let marked = assets[0];
	mark(&db, marked).unwrap();
	let ordinary =
		register_rows(&engine, &op(1), Admission::Ordinary, vec![spend(&[marked], &assets[1..2])]);
	std::assert_matches!(ordinary, Err(RegisterError::Disclosed(asset)) if asset == marked);
	let reclaim =
		register_rows(&engine, &op(1), Admission::Reclaim, vec![spend(&[marked], &assets[2..3])]);
	assert!(reclaim.is_ok(), "a reclaim takes back a coin that was handed out: {reclaim:?}");
}

/// Two products of one wallet can pay each other. The payee names the coin by its
/// account, as it does any coin that a peer sent, so the mark on our own coin does
/// not stop the claim.
#[test]
fn a_payee_in_the_same_wallet_claims_a_coin_that_was_handed_out() {
	let db = ledger();
	let engine = unbuilt_engine(db.clone());
	let assets = coins(&db, 2);
	let handed_out = assets[0];
	mark(&db, handed_out).unwrap();
	block_on(db.write(move |tx| commit_marks(tx, &[handed_out]))).unwrap();
	let (_, account) = coin_key(&[1; 32], PurseId::MAIN, INSTALLATION, 0).unwrap();
	let claimed = Asset::PeerCoin(account);

	let import =
		register_rows(&engine, &op(1), Admission::Ordinary, vec![spend(&[claimed], &assets[1..])]);

	assert!(import.is_ok(), "the payee claims it like any peer's coin: {import:?}");
	let view = block_on(db.read(snapshot)).unwrap();
	assert_eq!(view.disclosure(&handed_out), Some(Disclosure::Committed { claimed_at: None }));
}

#[test]
fn a_held_coin_cannot_be_marked_for_export() {
	let db = ledger();
	let engine = unbuilt_engine(db.clone());
	let assets = coins(&db, 2);
	register_rows(&engine, &op(1), Admission::Ordinary, vec![spend(&assets[..1], &assets[1..2])])
		.unwrap();
	let held = assets[0];
	std::assert_matches!(mark(&db, held), Err(MarkError::AssetTaken(asset)) if asset == held);
}

#[test]
fn the_snapshot_indexes_consumers_and_creators() {
	let db = ledger();
	let engine = unbuilt_engine(db.clone());
	let assets = coins(&db, 4);
	let mint = register_rows(
		&engine,
		&op(1),
		Admission::Ordinary,
		vec![spend(&assets[..1], &assets[1..2])],
	)
	.unwrap();
	let next = register_rows(
		&engine,
		&op(2),
		Admission::Ordinary,
		vec![spend(&assets[1..2], &assets[2..3])],
	)
	.unwrap();
	let view = block_on(db.read(snapshot)).unwrap();
	let registrations = view.registrations();
	let record = registrations.record(next[0]).unwrap();
	assert_eq!(record.operation, op(2));
	assert_eq!(record.state.status, DurableTxStatus::PendingSubmission);
	assert_eq!(registrations.creator(&assets[1]).map(|facts| facts.record), Some(mint[0]));
	let consumers: Vec<_> = registrations.consumers(&assets[1]).map(|facts| facts.record).collect();
	assert_eq!(consumers, next);
	assert_eq!(registrations.operation_records(&op(1)).count(), 1);
}
