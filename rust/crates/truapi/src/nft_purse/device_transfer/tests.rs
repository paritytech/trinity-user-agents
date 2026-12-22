use core::num::NonZeroU32;
use std::sync::Arc;

use futures::{StreamExt, executor::block_on};
use tempfile::TempDir;
use truapi::latest::{NftPurseChequeDestination, NftPurseReceiveKey};

use super::*;
use crate::{
	host_logic::x25519_seal::X25519PrivateKey,
	installation::{InstallationId, InstallationStatus},
	nft::{ItemKey, NftLedger, NftLedgerDeps, TestInstallation, test_ledger_deps, unmoved_holding},
	nft_purse::test_purses,
	store::open_temporary_core_db,
};

const INACTIVE: InstallationStatus = InstallationStatus::Inactive { active: None };

/// The purse calls of one phone of the test user.
struct Phone {
	_dir: TempDir,
	purses: NftPurses,
	installation: Arc<TestInstallation>,
}

/// A phone with a fresh database that is the active installation.
fn phone(installation_byte: u8) -> Phone {
	let (dir, db) = open_temporary_core_db();
	let id = InstallationId([installation_byte; 32]);
	let installation = Arc::new(TestInstallation::active(id));
	let deps = NftLedgerDeps { installation: installation.clone(), ..test_ledger_deps(db.clone()) };
	let purses = NftPurses { ledger: NftLedger::new(deps), ..test_purses(db) };
	Phone { _dir: dir, purses, installation }
}

impl Phone {
	fn allocate_held(&self, purse: PurseId, count: u32) -> Vec<ItemKey> {
		let count = NonZeroU32::new(count).unwrap();
		let keys = block_on(self.purses.ledger.allocate_items(purse, count)).unwrap();
		let holdings = keys.iter().map(|key| (*key, Some(unmoved_holding(7)))).collect();
		block_on(self.purses.ledger.record_holdings(holdings)).unwrap();
		keys
	}

	/// What this phone sends when it hands over.
	fn exported(&self) -> NftTransferBatch {
		self.installation.report(InstallationStatus::HandingOver);
		block_on(self.purses.transfer_batch()).unwrap()
	}

	fn watched_keys(&self) -> Vec<ItemKey> {
		let mut keys = block_on(self.purses.ledger.observe_item_keys().next()).unwrap().unwrap();
		keys.sort();
		keys
	}
}

/// A phone with a product's purse, keys in it and in the main purse, and a
/// cheque over one of its items.
fn used_phone() -> Phone {
	let phone = phone(0x01);
	let product = ProductId::for_test("tickets.dot");
	let purse = block_on(phone.purses.create_purse(&product, "Tickets".to_owned())).unwrap();
	phone.allocate_held(PurseId::MAIN, 2);
	let items = phone.allocate_held(purse, 3);
	let receive_key = X25519PrivateKey::from([3; 32]).public_key().0;
	let to = NftPurseChequeDestination::Ephemeral(NftPurseReceiveKey(receive_key));
	let prepared =
		block_on(phone.purses.prepare_cheque(&product, purse, &to, [items[1]].into())).unwrap();
	block_on(prepared.create(1_700_000_000_000)).unwrap();
	phone
}

/// A phone that waits for the data of the active one.
fn receiving_phone() -> Phone {
	let phone = phone(0x02);
	phone.installation.report(INACTIVE);
	phone
}

/// Whatever the export leaves out or the import misreads is lost for good, so
/// the new phone must be able to send on exactly what it received.
#[test]
fn a_phone_that_received_a_batch_exports_the_same_batch() {
	let old = used_phone();
	let new = receiving_phone();
	let batch = old.exported();
	assert_eq!(batch.ledger.purses.len(), 1);
	assert_eq!(batch.ledger.highest_indices.len(), 2);
	assert_eq!(batch.ledger.handoffs.len(), 1);
	assert_eq!(batch.cheques.len(), 1);

	block_on(new.purses.apply_transfer_batch(batch.clone())).unwrap();

	assert_eq!(new.watched_keys(), old.watched_keys());
	assert_eq!(new.exported(), batch);
}

/// The old phone sends everything again after each reconnect.
#[test]
fn storing_a_batch_twice_changes_nothing() {
	let batch = used_phone().exported();
	let new = receiving_phone();

	block_on(new.purses.apply_transfer_batch(batch.clone())).unwrap();
	block_on(new.purses.apply_transfer_batch(batch.clone())).unwrap();

	assert_eq!(new.exported(), batch);
}

/// The other cheques, and the handoffs that keep given away items from being
/// spent, are stored even when one cheque is broken.
#[test]
fn a_cheque_that_does_not_decode_is_skipped_and_the_rest_is_stored() {
	let batch = used_phone().exported();
	let new = receiving_phone();
	let broken = TransferredCheque { cheque: vec![0xff], ..batch.cheques[0].clone() };
	let with_broken = NftTransferBatch {
		cheques: [vec![broken], batch.cheques.clone()].concat(),
		..batch.clone()
	};

	block_on(new.purses.apply_transfer_batch(with_broken)).unwrap();

	assert_eq!(new.exported(), batch);
}

/// The host splits a batch over several messages and stores each when it
/// arrives, purses first.
#[test]
fn a_batch_split_over_several_messages_is_stored_whole() {
	let batch = used_phone().exported();
	let new = receiving_phone();
	let empty = TransferredLedger { purses: vec![], highest_indices: vec![], handoffs: vec![] };
	let TransferredLedger { purses, highest_indices, handoffs } = batch.ledger.clone();
	let ledger_parts = [
		TransferredLedger { purses, ..empty.clone() },
		TransferredLedger { handoffs, ..empty.clone() },
		TransferredLedger { highest_indices, ..empty.clone() },
	];

	for ledger in ledger_parts {
		let part = NftTransferBatch { ledger, cheques: vec![] };
		block_on(new.purses.apply_transfer_batch(part)).unwrap();
	}
	let cheques = NftTransferBatch { ledger: empty, cheques: batch.cheques.clone() };
	block_on(new.purses.apply_transfer_batch(cheques)).unwrap();

	assert_eq!(new.exported(), batch);
}

/// The data comes from another phone, and a panic would end the app on every
/// retry instead of failing the import.
#[test]
fn a_revision_the_database_cannot_hold_is_an_error() {
	let mut batch = used_phone().exported();
	let revision = batch.ledger.handoffs[0].revision.as_mut().unwrap();
	revision.state_nonce = u64::MAX;
	let new = receiving_phone();

	let stored = block_on(new.purses.apply_transfer_batch(batch));

	std::assert_matches!(stored, Err(ApplyTransferError::Db(_)));
}
