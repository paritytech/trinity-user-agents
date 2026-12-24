use core::num::NonZeroU32;
use std::{collections::BTreeMap, pin::pin, sync::Arc};

use futures::{FutureExt, executor::block_on};
use tempfile::TempDir;
use truapi::latest::{NftPurseReceiveKey, X25519PublicKey};

use super::*;
use crate::{
	host_logic::x25519_seal::X25519Keypair,
	installation::InstallationStatus,
	nft::{
		ItemRefusal, NftLedgerDeps, PageRequest, TEST_INSTALLATION, TestInstallation,
		scarcity_revoke_hint, test_ledger_deps, unmoved_holding,
	},
	nft_purse::test_purses,
	store::open_temporary_core_db,
};

const FROM: PurseId = PurseId(0);

/// The creation time test cheques are created at, in Unix milliseconds.
const CREATED_AT: u64 = 1_700_000_000_000;

/// Purse calls over a fresh database whose purse 0 holds `count` items.
fn purses_holding(count: u32) -> (TempDir, NftPurses, Vec<ItemKey>) {
	let (dir, db) = open_temporary_core_db();
	let purses = test_purses(db);
	block_on(purses.create_purse(&creator("tickets.dot"), "Tickets".to_owned())).unwrap();
	let count = NonZeroU32::new(count).unwrap();
	let keys = block_on(purses.ledger.allocate_items(FROM, count)).unwrap();
	let holding =
		|(index, key): (usize, &ItemKey)| (*key, Some(unmoved_holding(100 + index as u64)));
	block_on(purses.ledger.record_holdings(keys.iter().enumerate().map(holding).collect()))
		.unwrap();
	(dir, purses, keys)
}

fn creator(id: &str) -> ProductId {
	ProductId::for_test(id)
}

fn create_test_cheque(
	purses: &NftPurses,
	product: &str,
	to: &NftPurseChequeDestination,
	keys: &[ItemKey],
) -> Result<NftPurseCheque, HandoffError<SealError>> {
	let items = keys.iter().copied().collect();
	let prepared = block_on(purses.prepare_cheque(&creator(product), FROM, to, items))?;
	block_on(prepared.create(CREATED_AT))
}

/// The keys `cheque` opens to with `secret`.
fn opened_keys(secret: &X25519PrivateKey, cheque: &NftPurseCheque) -> Vec<ItemKey> {
	let opened = open_cheque(secret, cheque).expect("the recipient opens the cheque");
	opened.iter().map(|item| item.key.key()).collect()
}

/// A cheque of `count` items sealed to a fresh ephemeral key, with that key.
fn sealed_test_cheque(count: u32) -> (TempDir, NftPurseCheque, X25519Keypair) {
	let (dir, purses, keys) = purses_holding(count);
	let recipient = X25519Keypair::generate().unwrap();
	let receive_key = NftPurseReceiveKey(recipient.public_key().0);
	let to = NftPurseChequeDestination::Ephemeral(receive_key);
	let cheque = create_test_cheque(&purses, "tickets.dot", &to, &keys).unwrap();
	(dir, cheque, recipient)
}

/// `cheque` with `plaintext` sealed to `recipient` in place of its secrets.
fn resealed(cheque: NftPurseCheque, recipient: &X25519Keypair, plaintext: &[u8]) -> NftPurseCheque {
	let sealed = SealedBox::seal(recipient.public_key(), plaintext).unwrap();
	NftPurseCheque { encrypted_secrets: sealed.to_bytes(), ..cheque }
}

fn available_keys(purses: &NftPurses) -> Vec<ItemKey> {
	let page = PageRequest { index: 0, size: const { NonZeroU32::new(100).unwrap() } };
	block_on(purses.ledger.available_items(FROM, page)).unwrap().items
}

/// Other hosts derive the same id from the receive key to find the cheque,
/// so the derivation must never change.
#[test]
fn an_ephemeral_cheque_id_is_the_domain_separated_hash_of_its_receive_key() {
	let to = NftPurseChequeDestination::Ephemeral(NftPurseReceiveKey([7; 32]));

	let id = cheque_id_for(&to);

	assert_eq!(
		hex::encode(id.0),
		"df0f719003b10f758a31933626292bad8b1318e1b59dc84eb10102d978f27162"
	);
}

/// Tags are stored, so a cheque id stays used across updates only while
/// the tag of a creator and an id never changes.
#[test]
fn a_handoff_tag_is_the_creator_a_dot_and_the_cheque_id() {
	let tag = handoff_tag(&creator("tickets.dot"), &NftPurseChequeId([9; 32]));

	assert_eq!(tag, HandoffTag([b"tickets.dot.".as_slice(), &[9; 32]].concat()));
}

/// The receiver deposits by rebuilding every item key from its secret, so the
/// holder of the receive key must open the cheque and get one secret per
/// listed item, in the listed order.
#[test]
fn the_receive_key_holder_opens_the_cheque_and_rebuilds_every_listed_key() {
	let (_dir, purses, keys) = purses_holding(3);
	let recipient = X25519Keypair::generate().unwrap();
	let public = recipient.public_key().0;
	let to = NftPurseChequeDestination::Ephemeral(NftPurseReceiveKey(public));

	let cheque = create_test_cheque(&purses, "tickets.dot", &to, &keys).unwrap();

	let mut sorted = keys.clone();
	sorted.sort();
	let expected = NftPurseCheque {
		version: 1,
		id: cheque_id_for(&to),
		recipient: NftPurseChequeRecipient::Ephemeral(NftPurseReceiveKey(public)),
		items: sorted.iter().map(|key| NftPurseItemKey(key.0)).collect(),
		encrypted_secrets: cheque.encrypted_secrets.clone(),
	};
	assert_eq!(cheque, expected);
	assert_eq!(opened_keys(recipient.private_key(), &cheque), sorted);
	assert_eq!(available_keys(&purses), vec![]);
}

/// A static receiver names the cheque itself and decrypts with its
/// long-lived key, which the cheque does not repeat.
#[test]
fn a_static_cheque_keeps_its_given_id_and_opens_with_the_static_key() {
	let (_dir, purses, keys) = purses_holding(1);
	let recipient = X25519Keypair::generate().unwrap();
	let public = recipient.public_key().0;
	let cheque_id = NftPurseChequeId([9; 32]);
	let to =
		NftPurseChequeDestination::Static { encryption_key: X25519PublicKey(public), cheque_id };

	let cheque = create_test_cheque(&purses, "tickets.dot", &to, &keys).unwrap();

	let expected = NftPurseCheque {
		version: 1,
		id: cheque_id,
		recipient: NftPurseChequeRecipient::Static,
		items: vec![NftPurseItemKey(keys[0].0)],
		encrypted_secrets: cheque.encrypted_secrets.clone(),
	};
	assert_eq!(cheque, expected);
	assert_eq!(opened_keys(recipient.private_key(), &cheque), keys);
}

/// A cheque id names one cheque of one product: a second cheque under it is
/// refused, while another product may use the same static id.
#[test]
fn a_cheque_id_is_unique_per_creating_product() {
	let (_dir, purses, keys) = purses_holding(3);
	let public = X25519Keypair::generate().unwrap().public_key().0;
	let cheque_id = NftPurseChequeId([9; 32]);
	let to =
		NftPurseChequeDestination::Static { encryption_key: X25519PublicKey(public), cheque_id };
	create_test_cheque(&purses, "tickets.dot", &to, &keys[..1]).unwrap();

	let again = create_test_cheque(&purses, "tickets.dot", &to, &keys[1..2]);
	let other_product = create_test_cheque(&purses, "other.dot", &to, &keys[2..]);

	std::assert_matches!(again, Err(HandoffError::TagInUse(_)));
	assert!(other_product.is_ok());
}

/// A cheque to a low-order key could be opened by anyone, so none is made and
/// the items stay spendable.
#[test]
fn a_cheque_to_a_low_order_key_is_refused_and_spends_nothing() {
	let (_dir, purses, keys) = purses_holding(1);
	let to = NftPurseChequeDestination::Static {
		encryption_key: X25519PublicKey([0; 32]),
		cheque_id: NftPurseChequeId([9; 32]),
	};

	let refused = create_test_cheque(&purses, "tickets.dot", &to, &keys);

	std::assert_matches!(refused, Err(HandoffError::Seal(SealError::LowOrderKey(_))));
	assert_eq!(available_keys(&purses), keys);
}

/// An item already handed off may be held by someone else, so it is never put
/// in a second cheque.
#[test]
fn an_item_in_a_cheque_cannot_go_into_another() {
	let (_dir, purses, keys) = purses_holding(1);
	let public = X25519Keypair::generate().unwrap().public_key().0;
	let first = NftPurseChequeDestination::Ephemeral(NftPurseReceiveKey(public));
	let second = NftPurseChequeDestination::Ephemeral(NftPurseReceiveKey([5; 32]));
	create_test_cheque(&purses, "tickets.dot", &first, &keys).unwrap();

	let refused = create_test_cheque(&purses, "tickets.dot", &second, &keys);

	std::assert_matches!(
		refused, Err(HandoffError::Item(ItemRefusal::Unavailable(key))) if key == keys[0]
	);
}

/// The recipient's deposit gives up once the sender's revoke takes an NFT,
/// which it can only tell by the revision the sender sealed for each key.
#[test]
fn the_recipient_opens_the_revision_the_sender_sealed_for_each_key() {
	let (_dir, purses, keys) = purses_holding(2);
	let recipient = X25519Keypair::generate().unwrap();
	let to = NftPurseChequeDestination::Ephemeral(NftPurseReceiveKey(recipient.public_key().0));
	let cheque = create_test_cheque(&purses, "tickets.dot", &to, &keys).unwrap();

	let opened = open_cheque(recipient.private_key(), &cheque).unwrap();

	let hints: BTreeMap<_, _> =
		opened.iter().map(|item| (item.key.key(), item.revoke_hint.clone())).collect();
	let hint_at = |index: usize| (keys[index], Some(scarcity_revoke_hint(100 + index as u64, 0)));
	assert_eq!(hints, BTreeMap::from([hint_at(0), hint_at(1)]));
}

/// Only this format is understood, so a cheque in another is not guessed at.
#[test]
fn a_cheque_of_another_version_is_corrupted() {
	let (_dir, cheque, recipient) = sealed_test_cheque(1);
	let other_version = NftPurseCheque { version: 0, ..cheque };

	let opened = open_cheque(recipient.private_key(), &other_version);

	assert!(matches!(opened, Err(CorruptedCheque::UnknownVersion(0))));
}

/// One key cannot be imported twice into the same deposit.
#[test]
fn a_cheque_listing_an_item_twice_is_corrupted() {
	let (_dir, cheque, recipient) = sealed_test_cheque(1);
	let items = vec![cheque.items[0], cheque.items[0]];
	let doubled = NftPurseCheque { items, ..cheque };

	let opened = open_cheque(recipient.private_key(), &doubled);

	assert!(matches!(opened, Err(CorruptedCheque::DuplicateItem(_))));
}

/// What a cheque holds must come from its sender, so anything that does
/// not decrypt with the recipient's key is refused.
#[test]
fn a_cheque_that_does_not_decrypt_is_corrupted() {
	let (_dir, cheque, recipient) = sealed_test_cheque(1);
	let truncated = |length: usize| NftPurseCheque {
		encrypted_secrets: cheque.encrypted_secrets[..length].to_vec(),
		..cheque.clone()
	};
	let mut low_order = cheque.clone();
	low_order.encrypted_secrets[..32].fill(0);
	let other_recipient = X25519Keypair::generate().unwrap();

	let without_ephemeral_key = open_cheque(recipient.private_key(), &truncated(31));
	let without_tag = open_cheque(recipient.private_key(), &truncated(32 + 12 + 15));
	let to_low_order = open_cheque(recipient.private_key(), &low_order);
	let to_another_key = open_cheque(other_recipient.private_key(), &cheque);

	assert!(matches!(without_ephemeral_key, Err(CorruptedCheque::Seal(SealError::TooShort(31)))));
	assert!(matches!(without_tag, Err(CorruptedCheque::Seal(SealError::TooShort(_)))));
	assert!(matches!(to_low_order, Err(CorruptedCheque::Seal(SealError::LowOrderKey(_)))));
	assert!(matches!(to_another_key, Err(CorruptedCheque::Seal(SealError::Decrypt))));
}

/// Only a list of 64-byte secrets can be moved from, so anything else that
/// decrypts is refused.
#[test]
fn a_cheque_whose_secrets_do_not_decode_is_corrupted() {
	let (_dir, cheque, recipient) = sealed_test_cheque(1);
	let garbled = resealed(cheque, &recipient, &[0x05, 0x01]);

	let opened = open_cheque(recipient.private_key(), &garbled);

	assert!(matches!(opened, Err(CorruptedCheque::Encoding(_))));
}

/// Every listed item must come with its secret, or the deposit would
/// promise items it cannot move.
#[test]
fn a_cheque_listing_more_items_than_it_holds_secrets_is_corrupted() {
	let (_dir, cheque, recipient) = sealed_test_cheque(1);
	let items = vec![cheque.items[0], NftPurseItemKey([0x0c; 32])];
	let extended = NftPurseCheque { items, ..cheque };

	let opened = open_cheque(recipient.private_key(), &extended);

	assert!(matches!(opened, Err(CorruptedCheque::SecretCount { secrets: 1, items: 2 })));
}

/// Bytes that are not a secret key could never sign a move, so the deposit
/// is refused before anything is registered.
#[test]
fn a_cheque_whose_secret_is_not_a_secret_key_is_corrupted() {
	let (_dir, cheque, recipient) = sealed_test_cheque(1);
	let entry = SealedChequeItem { secret: [0xff; 64], revoke_hint: None };
	let not_a_key = resealed(cheque, &recipient, &vec![entry].encode());

	let opened = open_cheque(recipient.private_key(), &not_a_key);

	assert!(matches!(opened, Err(CorruptedCheque::InvalidSecret { position: 0 })));
}

/// The items are in the clear and not bound to the ciphertext, so a
/// cheque whose listed items were reordered or replaced must not open.
#[test]
fn a_cheque_whose_secrets_sign_for_other_items_is_corrupted() {
	let (_dir, cheque, recipient) = sealed_test_cheque(2);
	let swapped = NftPurseCheque { items: vec![cheque.items[1], cheque.items[0]], ..cheque };

	let opened = open_cheque(recipient.private_key(), &swapped);

	assert!(
		matches!(opened, Err(CorruptedCheque::KeyMismatch { listed, .. }) if listed == swapped.items[0])
	);
}

fn listed_cheques(purses: &NftPurses, product: &str) -> Vec<NftPurseChequeRecord> {
	block_on(purses.list_cheques(&creator(product))).unwrap()
}

fn listed_cheque_ids(purses: &NftPurses, product: &str) -> Vec<NftPurseChequeId> {
	listed_cheques(purses, product)
		.into_iter()
		.map(|record| record.cheque.id)
		.collect()
}

fn static_cheque_to_fresh_key(cheque_id: [u8; 32]) -> NftPurseChequeDestination {
	let public = X25519Keypair::generate().unwrap().public_key().0;
	NftPurseChequeDestination::Static {
		encryption_key: X25519PublicKey(public),
		cheque_id: NftPurseChequeId(cheque_id),
	}
}

/// A product that lost a cheque delivers it again from the list, so the list
/// must give back the very bytes it was handed, not a resealed copy.
#[test]
fn a_created_cheque_is_listed_as_it_was_returned() {
	let (_dir, purses, keys) = purses_holding(1);
	let to = static_cheque_to_fresh_key([9; 32]);

	let cheque = create_test_cheque(&purses, "tickets.dot", &to, &keys).unwrap();

	let expected = NftPurseChequeRecord {
		cheque,
		from: NftPurseId(FROM.0),
		destination: to,
		created_at: CREATED_AT,
	};
	assert_eq!(listed_cheques(&purses, "tickets.dot"), vec![expected]);
}

/// Cheques come back in the order they were created, which is not the order
/// of their ids, and only to the product that created them, so one product
/// never sees another's, even under the same static cheque id.
#[test]
fn cheques_are_listed_oldest_first_to_their_creator_only() {
	let (_dir, purses, keys) = purses_holding(3);
	let first = create_test_cheque(
		&purses,
		"tickets.dot",
		&static_cheque_to_fresh_key([9; 32]),
		&keys[..1],
	);
	let foreign =
		create_test_cheque(&purses, "other.dot", &static_cheque_to_fresh_key([9; 32]), &keys[1..2]);
	let second = create_test_cheque(
		&purses,
		"tickets.dot",
		&static_cheque_to_fresh_key([1; 32]),
		&keys[2..],
	);

	let own = listed_cheque_ids(&purses, "tickets.dot");
	let others = listed_cheque_ids(&purses, "other.dot");

	assert_eq!(own, vec![first.unwrap().id, second.unwrap().id]);
	assert_eq!(others, vec![foreign.unwrap().id]);
}

/// A cheque refused for reusing an id handed nothing off and reached nobody,
/// so there is nothing to recover and it must not be listed.
#[test]
fn a_refused_cheque_is_not_listed() {
	let (_dir, purses, keys) = purses_holding(2);
	let to = static_cheque_to_fresh_key([9; 32]);
	let cheque = create_test_cheque(&purses, "tickets.dot", &to, &keys[..1]).unwrap();

	let reused_id = create_test_cheque(
		&purses,
		"tickets.dot",
		&static_cheque_to_fresh_key([9; 32]),
		&keys[1..],
	);

	std::assert_matches!(reused_id, Err(HandoffError::TagInUse(_)));
	assert_eq!(listed_cheque_ids(&purses, "tickets.dot"), vec![cheque.id]);
}

/// The user can confirm a cheque after the old phone read its purses for the
/// transfer. The new phone would not know of the cheque and could spend its
/// items. The cheque is therefore created only if this phone becomes active
/// again.
#[test]
fn a_cheque_confirmed_during_a_handover_waits_until_the_handover_ends() {
	let (_dir, mut purses, keys) = purses_holding(1);
	let installation = Arc::new(TestInstallation::active(TEST_INSTALLATION));
	purses.ledger = NftLedger::new(NftLedgerDeps {
		installation: installation.clone(),
		..test_ledger_deps(purses.db.clone())
	});
	let to = NftPurseChequeDestination::Ephemeral(NftPurseReceiveKey([9; 32]));
	let items = keys.iter().copied().collect();
	let prepared =
		block_on(purses.prepare_cheque(&creator("tickets.dot"), FROM, &to, items)).unwrap();

	installation.report(InstallationStatus::HandingOver);
	let mut created = pin!(prepared.create(CREATED_AT));
	assert!(created.as_mut().now_or_never().is_none());
	let recorded = purses.db.read(|conn| dao::cheques_of(conn, &creator("tickets.dot")));
	let during_handover = block_on(recorded).unwrap();
	installation.report(InstallationStatus::Active);

	assert_eq!(during_handover, []);
	assert!(block_on(created).is_ok());
}
