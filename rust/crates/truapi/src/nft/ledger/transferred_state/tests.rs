use futures::{StreamExt, executor::block_on};
use tempfile::TempDir;

use super::*;
use crate::{
	durable::DurableTxId,
	nft::{
		OperationKey, PurseTag, TransferRequest, TransferType,
		testing::{
			TEST_INSTALLATION, allocate_held_items, finalize_transfer, insert_item_row, test_ledger,
		},
	},
	store::{Db, open_temporary_core_db},
};

const PURSE: PurseId = PurseId(0);

fn ledger_over_fresh_db() -> (TempDir, Db, NftLedger) {
	let (dir, db) = open_temporary_core_db();
	let ledger = test_ledger(db.clone());
	(dir, db, ledger)
}

fn owned_purse(name: &str) -> PurseRecord {
	PurseRecord { id: PURSE, name: name.to_owned(), tag: PurseTag(b"tickets.dot".to_vec()) }
}

fn recovered_purse() -> PurseRecord {
	PurseRecord { id: PURSE, name: "Recovered purse 0".to_owned(), tag: PurseTag::default() }
}

/// A received state with one purse, whose highest indices are
/// `highest_indices`.
fn state_with_purse(
	record: PurseRecord,
	highest_indices: Vec<HighestItemIndex>,
) -> TransferredLedger {
	let purse = TransferredPurse { record, highest_indices };
	TransferredLedger { purses: vec![purse], handoffs: vec![] }
}

/// Both phones can have the same purse, for example when the user activates a
/// new phone without a transfer and later transfers back. A product finds its
/// purse only by the owner, so a purse without an owner must not erase one.
#[test]
fn a_received_purse_replaces_the_one_at_its_id_unless_it_has_no_owner() {
	let (_dir, _db, ledger) = ledger_over_fresh_db();
	let purse_after = |received: PurseRecord| {
		block_on(ledger.apply_transferred_state(state_with_purse(received, vec![]))).unwrap();
		block_on(ledger.purse(PURSE)).unwrap()
	};

	assert_eq!(purse_after(recovered_purse()), Some(recovered_purse()));
	assert_eq!(purse_after(owned_purse("Tickets")), Some(owned_purse("Tickets")));
	assert_eq!(purse_after(recovered_purse()), Some(owned_purse("Tickets")));
	assert_eq!(purse_after(owned_purse("Renamed")), Some(owned_purse("Renamed")));
}

/// Recovery records only keys that hold an NFT. An NFT can still arrive at any
/// other key up to the highest index, so all of them must be recorded. A key
/// that is already recorded stays as it is.
#[test]
fn every_key_up_to_the_highest_index_is_recorded_around_those_already_there() {
	let (_dir, db, ledger) = ledger_over_fresh_db();
	block_on(ledger.create_purse("Tickets".to_owned(), PurseTag::default())).unwrap();
	let already_recorded = ItemKey([0x07; 32]);
	insert_item_row(&db, already_recorded, 2);
	let highest = HighestItemIndex { installation: TEST_INSTALLATION, index: ItemIndex(4) };

	let state = state_with_purse(owned_purse("Tickets"), vec![highest]);
	block_on(ledger.apply_transferred_state(state)).unwrap();

	let slot =
		|index| ItemSlot { purse: PURSE, installation: TEST_INSTALLATION, index: ItemIndex(index) };
	let derived = ledger.keys.derive_item_keys(&[slot(0), slot(1), slot(3), slot(4)]).unwrap();
	let mut expected = [derived, vec![already_recorded]].concat();
	expected.sort();
	let mut watched = block_on(ledger.observe_item_keys().next()).unwrap().unwrap();
	watched.sort();
	assert_eq!(watched, expected);
}

/// The host warns the user about moves that the transfer does not carry. A final
/// move needs no warning.
#[test]
fn only_moves_that_are_not_final_are_in_flight() {
	let (_dir, db, ledger) = ledger_over_fresh_db();
	block_on(ledger.create_purse("tickets".to_owned(), PurseTag::default())).unwrap();
	for (byte, input) in allocate_held_items(&ledger, PURSE, 2).into_iter().enumerate() {
		let operation = OperationKey::new(b"product", [u8::try_from(byte).unwrap(); 32]);
		let transfer = TransferType::Foreign { input, into: ItemKey([0xee; 32]) };
		block_on(ledger.start_transfers(TransferRequest { operation, from: PURSE, transfer }))
			.unwrap();
	}
	let before = block_on(ledger.count_moves_in_flight()).unwrap();

	finalize_transfer(&db, DurableTxId(1));

	assert_eq!(before, 2);
	assert_eq!(block_on(ledger.count_moves_in_flight()).unwrap(), 1);
}

/// `export_core_data` checks the status before it calls the ledger. If the
/// transfer fails in between, writes are allowed again, and the state that the
/// ledger reads could be incomplete.
#[test]
fn the_state_is_not_read_once_the_handover_ended() {
	let (_dir, _db, ledger) = ledger_over_fresh_db();

	let refused = block_on(ledger.transferred_state());

	std::assert_matches!(
		refused,
		Err(ReadDeviceTransferError::NotHandingOver(InstallationStatus::Active))
	);
}
