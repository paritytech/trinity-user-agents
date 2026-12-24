use futures::{StreamExt, executor::block_on};
use subxt::utils::H256;

use super::*;
use crate::{
	nft::{NftLedger, PurseTag, test_ledger, unmoved_holding},
	store::{Db, open_temporary_core_db},
};

fn item_key(byte: u8) -> ItemKey {
	ItemKey([byte; 32])
}

fn transfer_at(byte: u8, state: TransferState) -> TransferProgress {
	TransferProgress {
		consumed: item_key(byte),
		minted: item_key(byte + 100),
		tx_hash: Some(H256([byte + 200; 32])),
		state,
	}
}

fn waiting(byte: u8) -> TransferProgress {
	TransferProgress { tx_hash: None, ..transfer_at(byte, TransferState::Waiting) }
}

fn landed(byte: u8) -> TransferProgress {
	transfer_at(byte, TransferState::Landed { finalized: false })
}

fn finalized(byte: u8) -> TransferProgress {
	transfer_at(byte, TransferState::Landed { finalized: true })
}

fn failed(byte: u8) -> TransferProgress {
	failed_for(byte, TransferFailure::Other)
}

fn failed_for(byte: u8, failure: TransferFailure) -> TransferProgress {
	transfer_at(byte, TransferState::Failed(failure))
}

fn failed_item(byte: u8, reason: NftPurseFailureReason) -> NftPurseFailedItem {
	NftPurseFailedItem { key: NftPurseItemKey([byte; 32]), reason }
}

fn cleared(byte: u8, finalized: bool) -> NftPurseClearedItem {
	let (consumed, minted) = (NftPurseItemKey([byte; 32]), NftPurseItemKey([byte + 100; 32]));
	NftPurseClearedItem { consumed, minted, finalized }
}

#[test]
fn nothing_landed_is_in_progress() {
	assert_eq!(fold_status(&[waiting(1), waiting(2)]), NftPurseStatus::InProgress);
}

#[test]
fn a_landed_transfer_makes_the_operation_clearing_and_lists_every_landed_transfer() {
	let status = fold_status(&[finalized(1), landed(2), waiting(3)]);

	assert_eq!(
		status,
		NftPurseStatus::Clearing { cleared: vec![cleared(1, true), cleared(2, false)] }
	);
}

#[test]
fn every_transfer_finalized_clears_the_operation() {
	let status = fold_status(&[finalized(2), finalized(1)]);

	let NftPurseStatus::Cleared { cleared: items, reference } = status else {
		panic!("{status:?}")
	};
	assert_eq!(items, vec![cleared(2, true), cleared(1, true)]);
	let leaf_items: Vec<_> = reference.leaves.iter().map(|(item, _)| item.0[0]).collect();
	assert_eq!(leaf_items, vec![1, 2]);
}

/// Each failed item carries its own reason. A product reads it to tell an
/// item the other side took from one that never arrived.
#[test]
fn each_failed_item_carries_why_its_transfer_failed() {
	let status = fold_status(&[
		failed_for(1, TransferFailure::MovedByOtherParty),
		failed_for(2, TransferFailure::TimedOut),
		failed_for(3, TransferFailure::Unfunded),
		failed_for(4, TransferFailure::MovesExhausted),
	]);

	let NftPurseStatus::Incomplete { failed, .. } = status else { panic!("{status:?}") };
	let expected = vec![
		failed_item(1, NftPurseFailureReason::MovedByOtherParty),
		failed_item(2, NftPurseFailureReason::TimedOut),
		failed_item(3, NftPurseFailureReason::Unfunded),
		failed_item(4, NftPurseFailureReason::MovesExhausted),
	];
	assert_eq!(failed, expected);
}

#[test]
fn settled_transfers_with_a_failure_are_incomplete_and_name_the_failed_items() {
	let status = fold_status(&[finalized(1), failed(2)]);

	let NftPurseStatus::Incomplete { cleared: items, failed, reference } = status else {
		panic!("{status:?}")
	};
	assert_eq!(items, vec![cleared(1, true)]);
	assert_eq!(failed, vec![failed_item(2, NftPurseFailureReason::Other)]);
	assert_eq!(reference.leaves, vec![(NftPurseItemKey([1; 32]), [201; 32])]);
}

#[test]
fn a_failure_beside_a_transfer_still_landing_is_not_terminal() {
	std::assert_matches!(fold_status(&[landed(1), failed(2)]), NftPurseStatus::Clearing { .. });
}

/// Verifiers recompute the root with `binary-merkle-tree`, so it must match
/// that crate's construction byte for byte.
#[test]
fn the_clearing_root_is_the_binary_merkle_root_of_the_encoded_leaves() {
	let transfers = [
		TransferProgress { tx_hash: Some(H256([4; 32])), ..finalized(3) },
		TransferProgress { tx_hash: Some(H256([2; 32])), ..finalized(1) },
	];

	let reference = clearing_reference(&transfers);

	let expected = "b4e4e38b8537fb079a236c1dce5c3b442dec0b44b42c04015ed0df9343aacf40";
	assert_eq!(hex::encode(reference.root), expected);
}

/// A product listens until the operation ends. Once every transfer is
/// final nothing changes in the ledger again, so the stream must end on
/// the terminal status itself rather than wait for another.
#[test]
fn the_status_stream_ends_with_its_terminal_status() {
	let (_dir, db) = open_temporary_core_db();
	let ledger = test_ledger(db.clone());
	let purses = crate::nft_purse::test_purses(db.clone());
	let caller = ProductId::for_test("tickets.dot");
	let item = held_item_in_new_purses(&ledger);
	let key = NftPurseIdempotencyKey([1; 32]);
	let items = BTreeSet::from([item]);
	let prepared = block_on(purses.prepare_rebalance(&caller, PurseId(0), PurseId(1), items, key));
	block_on(prepared.unwrap().start()).unwrap();
	finalize_every_transfer(&db);

	let observed = block_on(async {
		let statuses = purses.observe_status(&caller, key).collect::<Vec<_>>();
		futures::future::select(Box::pin(statuses), futures_timer::Delay::new(TIMEOUT)).await
	});

	let futures::future::Either::Left((statuses, _)) = observed else {
		panic!("the stream did not end after its terminal status")
	};
	std::assert_matches!(statuses[..], [Ok(Some(NftPurseStatus::Cleared { .. }))], "{statuses:?}");
}

const TIMEOUT: core::time::Duration = core::time::Duration::from_secs(5);

/// A key of purse 0, holding an NFT, with purse 1 beside it.
fn held_item_in_new_purses(ledger: &NftLedger) -> ItemKey {
	for name in ["from", "to"] {
		block_on(ledger.create_purse(name.to_owned(), PurseTag::default())).unwrap();
	}
	let one = core::num::NonZeroU32::MIN;
	let key = block_on(ledger.allocate_items(PurseId(0), one)).unwrap()[0];
	let held = unmoved_holding(7);
	block_on(ledger.record_holdings(vec![(key, Some(held))])).unwrap();
	key
}

fn finalize_every_transfer(db: &Db) {
	let finalize = |tx: &rusqlite::Transaction<'_>| {
		tx.execute(
			"UPDATE durable_tx SET status = 'FINALIZED_SUCCESS', tx_hash = ?1",
			[[9u8; 32]],
		)?;
		Ok(())
	};
	block_on(db.write(finalize)).unwrap();
}
