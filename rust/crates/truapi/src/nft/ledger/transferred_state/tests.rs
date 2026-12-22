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

fn only_purses(purses: Vec<PurseRecord>) -> TransferredLedger {
	TransferredLedger { purses, highest_indices: vec![], handoffs: vec![] }
}

/// A user who skipped a transfer and then goes back by one meets the same
/// purse on both phones. The product finds its purse only by the owner, so the
/// owner survives whichever phone sends, and the later owner wins.
#[test]
fn a_received_purse_replaces_the_one_at_its_id_unless_it_has_no_owner() {
	let (_dir, _db, ledger) = ledger_over_fresh_db();
	let purse_after = |received: PurseRecord| {
		block_on(ledger.apply_transferred_state(only_purses(vec![received]))).unwrap();
		block_on(ledger.purse(PURSE)).unwrap()
	};

	assert_eq!(purse_after(recovered_purse()), Some(recovered_purse()));
	assert_eq!(purse_after(owned_purse("Tickets")), Some(owned_purse("Tickets")));
	assert_eq!(purse_after(recovered_purse()), Some(owned_purse("Tickets")));
	assert_eq!(purse_after(owned_purse("Renamed")), Some(owned_purse("Renamed")));
}

/// After a skip, recovery recorded only the keys that held something. The
/// others are filled in, because an NFT can still arrive at any of them, and
/// the recorded key keeps its row.
#[test]
fn every_key_up_to_the_highest_index_is_recorded_around_those_already_there() {
	let (_dir, db, ledger) = ledger_over_fresh_db();
	block_on(ledger.apply_transferred_state(only_purses(vec![owned_purse("Tickets")]))).unwrap();
	let already_recorded = ItemKey([0x07; 32]);
	insert_item_row(&db, already_recorded, 2);
	let highest = TransferredIndex {
		purse: PURSE,
		installation: TEST_INSTALLATION,
		highest_index: ItemIndex(4),
	};
	let state = TransferredLedger { highest_indices: vec![highest], ..only_purses(vec![]) };

	block_on(ledger.apply_transferred_state(state)).unwrap();

	let slot = |index| ItemSlot {
		purse: PURSE,
		installation: TEST_INSTALLATION,
		index: ItemIndex(index),
	};
	let derived = ledger.keys.derive_item_keys(&[slot(0), slot(1), slot(3), slot(4)]).unwrap();
	let mut expected = [derived, vec![already_recorded]].concat();
	expected.sort();
	let mut watched = block_on(ledger.observe_item_keys().next()).unwrap().unwrap();
	watched.sort();
	assert_eq!(watched, expected);
}

/// The user is warned about moves the transfer leaves behind, and a final one
/// is not left behind.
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

/// The dispatch checks the status before it calls the ledger, and a transfer
/// can fail between the two. Writes commit again then, so the state would be
/// incomplete.
#[test]
fn the_state_is_not_read_once_the_handover_ended() {
	let (_dir, _db, ledger) = ledger_over_fresh_db();

	let refused = block_on(ledger.transferred_state());

	std::assert_matches!(
		refused,
		Err(ReadTransferError::NotHandingOver(InstallationStatus::Active))
	);
}
