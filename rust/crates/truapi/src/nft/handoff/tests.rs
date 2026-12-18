use std::{collections::BTreeMap, num::NonZeroU32, sync::Arc};

use futures::executor::block_on;
use tempfile::TempDir;

use super::*;
use crate::{
	nft::{
		ItemSecret, ItemSecrets, ItemSlot, NftLedger, NftLedgerDeps, PageRequest, PurseTag,
		RevokeDetectionHint, TrackedHolding,
		scarcity::InstanceRevision,
		testing::{test_ledger_deps, unmoved_holding},
	},
	store::{CORE_DB_FILE, Db, open_temporary_core_db},
};

const FROM: PurseId = PurseId(0);

/// A ledger with one purse whose `count` keys each hold an NFT.
struct HeldItems {
	dir: TempDir,
	db: Db,
	ledger: NftLedger,
	keys: Vec<ItemKey>,
}

fn held_items_with(count: u32, deps: impl FnOnce(Db) -> NftLedgerDeps) -> HeldItems {
	let (dir, db) = open_temporary_core_db();
	let ledger = NftLedger::new(deps(db.clone()));
	block_on(ledger.create_purse("from".to_owned(), PurseTag::default())).unwrap();
	let keys = block_on(ledger.allocate_items(FROM, NonZeroU32::new(count).unwrap())).unwrap();
	let holding =
		|(index, key): (usize, &ItemKey)| (*key, Some(unmoved_holding(100 + index as u64)));
	block_on(ledger.record_holdings(keys.iter().enumerate().map(holding).collect())).unwrap();
	HeldItems { dir, db, ledger, keys }
}

fn held_items(count: u32) -> HeldItems {
	held_items_with(count, test_ledger_deps)
}

fn handoff_request(keys: &[ItemKey], tag: &[u8]) -> HandoffRequest {
	HandoffRequest {
		from: FROM,
		keys: keys.iter().copied().collect(),
		tag: HandoffTag(tag.to_vec()),
	}
}

/// The public key each handed secret rebuilds.
fn public_keys_of(secrets: &[HandedOffItem]) -> Result<Vec<ItemKey>, schnorrkel::SignatureError> {
	let public_key = |handed_off: &HandedOffItem| {
		let imported = schnorrkel::SecretKey::from_bytes(handed_off.secret.as_bytes())?;
		Ok(ItemKey(imported.to_public().to_bytes()))
	};
	secrets.iter().map(public_key).collect()
}

fn hand_off_rebuilding_keys(
	items: &HeldItems,
	keys: &[ItemKey],
	tag: &[u8],
) -> Result<Vec<ItemKey>, HandoffError<schnorrkel::SignatureError>> {
	block_on(items.ledger.hand_off(handoff_request(keys, tag), public_keys_of, |_, _| Ok(())))
}

fn available_keys(items: &HeldItems) -> Vec<ItemKey> {
	let page = PageRequest { index: 0, size: const { NonZeroU32::new(100).unwrap() } };
	block_on(items.ledger.available_items(FROM, page)).unwrap().items
}

/// The instance and revision of every handoff row, as stored.
fn handoff_revisions(items: &HeldItems) -> Vec<InstanceRevision> {
	let read = |conn: &Connection| {
		let sql = "SELECT instance, state_nonce FROM nft_consumption WHERE kind = 'HANDOFF'";
		let mut statement = conn.prepare(sql)?;
		let revision = |row: &rusqlite::Row<'_>| {
			let instance: i64 = row.get(0)?;
			let state_nonce: i64 = row.get(1)?;
			Ok(InstanceRevision { instance: instance as u64, state_nonce: state_nonce as u64 })
		};
		let rows = statement.query_map([], revision)?;
		Ok(rows.collect::<Result<_, _>>()?)
	};
	block_on(items.db.read(read)).unwrap()
}

fn handoff_rows(items: &HeldItems) -> i64 {
	let count = |conn: &Connection| {
		let sql = "SELECT count(*) FROM nft_consumption WHERE kind = 'HANDOFF'";
		Ok(conn.query_row(sql, [], |row| row.get(0))?)
	};
	block_on(items.db.read(count)).unwrap()
}

/// The receiver rebuilds each item key from its secret, in the order the
/// cheque lists the keys, so the seal must get the secrets of exactly those
/// keys, sorted by key.
#[test]
fn the_seal_gets_the_secret_of_each_key_in_key_order() {
	let items = held_items(3);
	let mut sorted = items.keys.clone();
	sorted.sort();

	let rebuilt = hand_off_rebuilding_keys(&items, &items.keys, b"cheque").unwrap();

	assert_eq!(rebuilt, sorted);
}

/// The recipient's deposit tells a revoke that won from an NFT that has not
/// arrived by the revision the key held it at, so the seal gets that revision
/// for each key.
#[test]
fn the_seal_gets_the_revision_each_key_holds_its_nft_at() {
	let items = held_items(2);
	let moved_once = TrackedHolding { state_nonce: 5, ..unmoved_holding(100) };
	block_on(items.ledger.record_holdings(vec![(items.keys[0], Some(moved_once))])).unwrap();
	let hints_of = |secrets: &[HandedOffItem]| {
		Ok::<_, ()>(secrets.iter().map(|handed_off| handed_off.revoke_hint.clone()).collect())
	};

	let request = handoff_request(&items.keys, b"cheque");
	let hints: Vec<_> = block_on(items.ledger.hand_off(request, hints_of, |_, _| Ok(()))).unwrap();

	let hint_at = |index: usize, state_nonce| {
		let revision = InstanceRevision { instance: 100 + index as u64, state_nonce };
		(items.keys[index], Some(RevokeDetectionHint::from(revision)))
	};
	let in_key_order: BTreeMap<_, _> = [hint_at(0, 5), hint_at(1, 0)].into();
	assert_eq!(hints, in_key_order.into_values().collect::<Vec<_>>());
}

/// The handoff row keeps the revision the cheque carries, so the sender's
/// revoke and the recipient's deposit compare against the same revision even
/// when the tracker records another one while the cheque is sealed.
#[test]
fn a_handoff_records_the_revision_the_cheque_carries() {
	let items = held_items(1);
	let path = items.dir.path().join(CORE_DB_FILE);
	let key = items.keys[0];
	let bump_while_sealing = move |_: &[HandedOffItem]| {
		let conn = Connection::open(&path)?;
		conn.execute("UPDATE nft_holding SET state_nonce = 9 WHERE key = ?1", [key.0])?;
		Ok::<_, rusqlite::Error>(())
	};

	let request = handoff_request(&items.keys, b"cheque");
	block_on(items.ledger.hand_off(request, bump_while_sealing, |_, _| Ok(()))).unwrap();

	assert_eq!(handoff_revisions(&items), vec![InstanceRevision { instance: 100, state_nonce: 0 }]);
}

/// Someone else may hold a handed-off secret, so the key must never be spent
/// again: not listed, and refused by the next handoff.
#[test]
fn a_handed_off_key_is_not_available_and_cannot_be_handed_off_again() {
	let items = held_items(2);
	hand_off_rebuilding_keys(&items, &items.keys[..1], b"first").unwrap();

	let again = hand_off_rebuilding_keys(&items, &items.keys[..1], b"second");

	assert_eq!(available_keys(&items), items.keys[1..].to_vec());
	std::assert_matches!(
		again, Err(HandoffError::Item(ItemRefusal::Unavailable(key))) if key == items.keys[0]
	);
}

/// A tag names one cheque, so a second handoff under it is refused and
/// writes nothing, even over other keys.
#[test]
fn a_tag_in_use_is_refused_and_writes_nothing() {
	let items = held_items(2);
	hand_off_rebuilding_keys(&items, &items.keys[..1], b"cheque").unwrap();

	let again = hand_off_rebuilding_keys(&items, &items.keys[1..], b"cheque");

	std::assert_matches!(again, Err(HandoffError::TagInUse(_)));
	assert_eq!(handoff_rows(&items), 1);
}

/// Secrets that were never sealed into a cheque reached nobody, so a failed
/// seal leaves the items spendable.
#[test]
fn a_refused_seal_writes_nothing() {
	let items = held_items(1);
	let refuse = |_: &[HandedOffItem]| Err::<(), _>("no recipient");

	let refused = block_on(items.ledger.hand_off(
		handoff_request(&items.keys, b"cheque"),
		refuse,
		|_, _| Ok(()),
	));

	std::assert_matches!(refused, Err(HandoffError::Seal("no recipient")));
	assert_eq!(available_keys(&items), items.keys);
	assert_eq!(handoff_rows(&items), 0);
}

/// A key the purse does not hold has no secret worth handing off, and the
/// check runs before any secret is exported.
#[test]
fn a_key_not_held_in_the_purse_is_refused_before_sealing() {
	let items = held_items(1);
	let not_held = ItemKey([0x55; 32]);
	let never_called =
		|_: &[HandedOffItem]| -> Result<(), ()> { panic!("sealed a refused handoff") };

	let refused = block_on(items.ledger.hand_off(
		handoff_request(&[items.keys[0], not_held], b"cheque"),
		never_called,
		|_, _| Ok(()),
	));

	std::assert_matches!(
		refused, Err(HandoffError::Item(ItemRefusal::NotFound(key))) if key == not_held
	);
	assert_eq!(handoff_rows(&items), 0);
}

/// Until the tracker recorded an NFT's moves, the core cannot tell whether
/// the recipient could import it fee-less, so the key is not handed off yet.
#[test]
fn a_key_whose_moves_are_not_recorded_yet_is_refused_as_unavailable() {
	let items = held_items(1);
	let forget = |tx: &rusqlite::Transaction<'_>| {
		tx.execute("UPDATE nft_holding SET moves = NULL", [])?;
		Ok(())
	};
	block_on(items.db.write(forget)).unwrap();
	let never_called =
		|_: &[HandedOffItem]| -> Result<(), ()> { panic!("sealed a refused handoff") };

	let refused = block_on(items.ledger.hand_off(
		handoff_request(&items.keys, b"cheque"),
		never_called,
		|_, _| Ok(()),
	));

	let untracked = items.keys[0];
	std::assert_matches!(
		refused, Err(HandoffError::Item(ItemRefusal::Unavailable(key))) if key == untracked
	);
	assert_eq!(handoff_rows(&items), 0);
}

/// An exporter with no session.
struct SignedOut;

impl ItemSecrets for SignedOut {
	fn derive_item_secrets(&self, _slots: &[ItemSlot]) -> Result<Vec<ItemSecret>, AuthorityError> {
		Err(AuthorityError::Disconnected)
	}
}

/// Without a session there are no secrets, and nothing is recorded as handed
/// off.
#[test]
fn a_signed_out_host_hands_nothing_off() {
	let signed_out = |db| NftLedgerDeps { secrets: Arc::new(SignedOut), ..test_ledger_deps(db) };
	let items = held_items_with(1, signed_out);

	let refused = hand_off_rebuilding_keys(&items, &items.keys, b"cheque");

	std::assert_matches!(refused, Err(HandoffError::Secrets(AuthorityError::Disconnected)));
	assert_eq!(handoff_rows(&items), 0);
}

/// A rebalance can register between the first read and the write. The write
/// checks again, so the item is never both moved and handed off.
#[test]
fn a_key_spent_while_sealing_is_refused_by_the_write() {
	let items = held_items(1);
	let path = items.dir.path().join(CORE_DB_FILE);
	let key = items.keys[0];
	let spend_while_sealing = move |secrets: &[HandedOffItem]| {
		let conn = Connection::open(&path)?;
		let sql =
			"INSERT INTO nft_consumption (key, kind, handoff_tag) VALUES (?1, 'HANDOFF', x'02')";
		conn.execute(sql, [key.0])?;
		Ok::<_, rusqlite::Error>(secrets.len())
	};

	let refused = block_on(items.ledger.hand_off(
		handoff_request(&items.keys, b"cheque"),
		spend_while_sealing,
		|_, _| Ok(()),
	));

	std::assert_matches!(
		refused, Err(HandoffError::Item(ItemRefusal::Unavailable(spent))) if spent == key
	);
	assert_eq!(handoff_rows(&items), 1);
}

/// Two cheques with one id can be sealed at once. The write checks the tag
/// again, so only the first is recorded.
#[test]
fn a_tag_used_while_sealing_is_refused_by_the_write() {
	let items = held_items(2);
	let path = items.dir.path().join(CORE_DB_FILE);
	let other_key = items.keys[1];
	let use_tag_while_sealing = move |secrets: &[HandedOffItem]| {
		let conn = Connection::open(&path)?;
		let sql = "INSERT INTO nft_consumption (key, kind, handoff_tag) VALUES (?1, 'HANDOFF', ?2)";
		conn.execute(sql, rusqlite::params![other_key.0, b"cheque".as_slice()])?;
		Ok::<_, rusqlite::Error>(secrets.len())
	};

	let request = handoff_request(&items.keys[..1], b"cheque");
	let refused = block_on(items.ledger.hand_off(request, use_tag_while_sealing, |_, _| Ok(())));

	std::assert_matches!(refused, Err(HandoffError::TagInUse(_)));
	assert_eq!(handoff_rows(&items), 1);
}

/// An empty handoff would seal nothing and record nothing; it is refused.
#[test]
fn a_handoff_of_no_keys_is_refused() {
	let items = held_items(1);

	let refused = hand_off_rebuilding_keys(&items, &[], b"cheque");

	std::assert_matches!(refused, Err(HandoffError::NoItems));
}

/// The caller records what it sealed in the handoff's own write, so a record
/// that fails must leave the keys unspent rather than spent with no record.
#[test]
fn a_failed_record_writes_nothing() {
	let items = held_items(1);
	let request = handoff_request(&items.keys, b"cheque");

	let refused = block_on(items.ledger.hand_off(request, public_keys_of, |_, _| {
		Err(DbError::Connection("record failed".to_owned()))
	}));

	std::assert_matches!(refused, Err(HandoffError::Db(DbError::Connection(_))));
	assert_eq!(available_keys(&items), items.keys);
	assert_eq!(handoff_rows(&items), 0);
}
