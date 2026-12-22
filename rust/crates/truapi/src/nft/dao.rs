//! Queries over the NFT tables, one SQL constant and one function each.

mod device_transfer;

use std::{collections::HashMap, rc::Rc};

use const_format::concatcp;
use futures::stream::BoxStream;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, named_params, types::Value};

pub use device_transfer::{
	count_live_transactions, handoffs, highest_indices, insert_missing_handoff, purses_except_main,
	recorded_indices, upsert_received_purses,
};

use super::{
	handoff::HandoffTag,
	holding::{HeldItem, TrackedHolding},
	keys::{ItemIndex, ItemKey, ItemSlot},
	purse::{PurseId, PurseRecord, PurseTag},
	scarcity::InstanceRevision,
};
use crate::{
	durable::{DurableTxId, LIVE_STATUSES},
	installation::InstallationId,
	store::{Db, DbError},
};

/// Where an item key that holds an NFT in a purse stands for that purse.
#[derive(Clone, PartialEq, Eq)]
pub enum KeyStanding {
	/// It holds an NFT but is handed off or the input of a live transaction.
	Spent,
	/// It holds an NFT at `slot` and nothing spends it.
	Idle {
		/// The instance it holds and its revision there, or `None` before
		/// the tracker recorded the revision.
		revision: Option<InstanceRevision>,
		/// Where it sits in the derivation tree.
		slot: ItemSlot,
		/// Fee-less moves the NFT used, or `None` before the tracker
		/// recorded them.
		moves: Option<u16>,
	},
}

const NEXT_PURSE_ID: &str = "SELECT COALESCE(MAX(id) + 1, 0) FROM nft_purse WHERE id < :main";

const INSERT_PURSE: &str = "INSERT INTO nft_purse (id, name, tag) VALUES (:id, :name, :tag)";

/// Inserts a purse under the next free id, or returns `None` when that id
/// would be [`PurseId::MAIN`]. Runs in the writer's transaction, so two
/// creates never take the same id.
pub fn insert_purse(
	tx: &Transaction<'_>,
	name: &str,
	tag: &PurseTag,
) -> Result<Option<PurseId>, DbError> {
	let next: u32 = tx
		.prepare_cached(NEXT_PURSE_ID)?
		.query_row(named_params! { ":main": PurseId::MAIN.0 }, |row| row.get(0))?;
	if next == PurseId::MAIN.0 {
		return Ok(None);
	}
	tx.prepare_cached(INSERT_PURSE)?
		.execute(named_params! { ":id": next, ":name": name, ":tag": tag.0 })?;
	Ok(Some(PurseId(next)))
}

const INSERT_RECOVERED_PURSE: &str =
	"INSERT INTO nft_purse (id, name, tag) VALUES (:id, :name, :tag) ON CONFLICT (id) DO NOTHING";

/// Records purse `id` as backup recovery recreates it: claimed by no caller,
/// with the empty tag, and named after its id. A purse already at `id` is
/// kept as it is.
pub fn insert_recovered_purse(tx: &Transaction<'_>, id: PurseId) -> Result<(), DbError> {
	let name = format!("Recovered purse {}", id.0);
	tx.prepare_cached(INSERT_RECOVERED_PURSE)?.execute(named_params! {
		":id": id.0,
		":name": name,
		":tag": PurseTag::default().0,
	})?;
	Ok(())
}

const INSERT_PENDING_RECOVERY: &str =
	"INSERT INTO nft_recovery (installation) VALUES (:installation) ON CONFLICT DO NOTHING";

/// Records that backup recovery has to scan `installation`, unless it is
/// already recorded, pending or finished.
pub fn insert_pending_recovery(
	tx: &Transaction<'_>,
	installation: InstallationId,
) -> Result<(), DbError> {
	tx.prepare_cached(INSERT_PENDING_RECOVERY)?
		.execute(named_params! { ":installation": installation.0 })?;
	Ok(())
}

const MARK_RECOVERY_DONE: &str = "INSERT INTO nft_recovery (installation, done)
	VALUES (:installation, 1) ON CONFLICT (installation) DO UPDATE SET done = 1";

/// Records that backup recovery has nothing more to scan under
/// `installation`.
pub fn mark_recovery_done(
	tx: &Transaction<'_>,
	installation: InstallationId,
) -> Result<(), DbError> {
	tx.prepare_cached(MARK_RECOVERY_DONE)?
		.execute(named_params! { ":installation": installation.0 })?;
	Ok(())
}

const MARK_ALL_RECOVERIES_PENDING: &str = "UPDATE nft_recovery SET done = 0";

/// Records that backup recovery has to scan every recorded installation
/// again.
pub fn mark_all_recoveries_pending(tx: &Transaction<'_>) -> Result<(), DbError> {
	tx.prepare_cached(MARK_ALL_RECOVERIES_PENDING)?.execute([])?;
	Ok(())
}

const PENDING_RECOVERIES: &str =
	"SELECT installation FROM nft_recovery WHERE done = 0 ORDER BY installation";

/// The installations backup recovery has recorded but not finished.
pub fn pending_recoveries(conn: &Connection) -> Result<Vec<InstallationId>, DbError> {
	let mut statement = conn.prepare_cached(PENDING_RECOVERIES)?;
	let rows = statement.query_map([], |row| Ok(InstallationId(row.get("installation")?)))?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const RECOVERY_FINISHED: &str = "SELECT EXISTS (SELECT 1 FROM nft_recovery)
	AND NOT EXISTS (SELECT 1 FROM nft_recovery WHERE done = 0)";

/// Whether backup recovery has read the installation registry on this
/// install and finished every installation it found there, now and after
/// each change.
pub fn observe_recovery_finished(db: &Db) -> BoxStream<'static, Result<bool, DbError>> {
	db.observe(RECOVERY_FINISHED, |statement| statement.query_row([], |row| row.get(0)))
}

const PURSE_IDS: &str = "SELECT id FROM nft_purse ORDER BY id";

/// The id of every purse, the main one included.
pub fn purse_ids(conn: &Connection) -> Result<Vec<PurseId>, DbError> {
	let mut statement = conn.prepare_cached(PURSE_IDS)?;
	let rows = statement.query_map([], |row| Ok(PurseId(row.get("id")?)))?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const PURSES_TAGGED: &str = "SELECT id, name, tag FROM nft_purse WHERE tag = :tag ORDER BY id";

/// Every purse carrying `tag`, by id.
pub fn purses_tagged(conn: &Connection, tag: &PurseTag) -> Result<Vec<PurseRecord>, DbError> {
	let mut statement = conn.prepare_cached(PURSES_TAGGED)?;
	let rows = statement.query_map(named_params! { ":tag": tag.0 }, purse_record)?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const PURSE: &str = "SELECT id, name, tag FROM nft_purse WHERE id = :id";

/// The purse with `id`, if any.
pub fn purse(conn: &Connection, id: PurseId) -> Result<Option<PurseRecord>, DbError> {
	let mut statement = conn.prepare_cached(PURSE)?;
	Ok(statement.query_row(named_params! { ":id": id.0 }, purse_record).optional()?)
}

const NEXT_ITEM_INDEX: &str = "SELECT COALESCE(MAX(idx) + 1, 0) FROM nft_item
	WHERE purse = :purse AND installation = :installation";

/// The first index of `purse` under `installation` no item has taken.
pub fn next_item_index(
	conn: &Connection,
	purse: PurseId,
	installation: &InstallationId,
) -> Result<u32, DbError> {
	let mut statement = conn.prepare_cached(NEXT_ITEM_INDEX)?;
	let params = named_params! { ":purse": purse.0, ":installation": installation.0 };
	Ok(statement.query_row(params, |row| row.get(0))?)
}

const INSERT_ITEM: &str = "INSERT INTO nft_item (key, purse, installation, idx)
	VALUES (:key, :purse, :installation, :idx)";

/// Records each key at its slot.
pub fn insert_items(tx: &Transaction<'_>, items: &[(ItemSlot, ItemKey)]) -> Result<(), DbError> {
	execute_for_each_item(tx, INSERT_ITEM, items)
}

const INSERT_MISSING_ITEM: &str = "INSERT INTO nft_item (key, purse, installation, idx)
	VALUES (:key, :purse, :installation, :idx) ON CONFLICT DO NOTHING";

/// Records each key at its slot, keeping any key or slot already recorded as
/// it is.
pub fn insert_missing_items(
	tx: &Transaction<'_>,
	items: &[(ItemSlot, ItemKey)],
) -> Result<(), DbError> {
	execute_for_each_item(tx, INSERT_MISSING_ITEM, items)
}

/// Runs `sql` once for each item, with its key and slot as parameters.
fn execute_for_each_item(
	tx: &Transaction<'_>,
	sql: &str,
	items: &[(ItemSlot, ItemKey)],
) -> Result<(), DbError> {
	let mut statement = tx.prepare_cached(sql)?;
	for (slot, key) in items {
		statement.execute(named_params! {
			":key": key.0,
			":purse": slot.purse.0,
			":installation": slot.installation.0,
			":idx": slot.index.0,
		})?;
	}
	Ok(())
}

/// Whether the key of `item` is spent: handed off, or the input of a live
/// transaction. An input of a failed transaction no longer counts.
const SPENT: &str = concatcp!(
	"EXISTS (SELECT 1 FROM nft_consumption AS spent
	LEFT JOIN durable_tx AS tx ON tx.id = spent.tx
	WHERE spent.key = item.key
	AND (spent.kind = 'HANDOFF' OR tx.status IN ",
	LIVE_STATUSES,
	"))"
);

const AVAILABLE_ITEMS: &str = concatcp!(
	"SELECT item.key FROM nft_item AS item
	JOIN nft_holding AS holding ON holding.key = item.key
	WHERE item.purse = :purse AND NOT ",
	SPENT,
	" ORDER BY item.idx
	LIMIT :limit OFFSET :offset"
);

/// Up to `limit` keys of `purse` that hold an NFT and are not spent,
/// skipping the first `offset`, ordered by slot.
pub fn available_items(
	conn: &Connection,
	purse: PurseId,
	limit: u64,
	offset: u64,
) -> Result<Vec<ItemKey>, DbError> {
	let mut statement = conn.prepare_cached(AVAILABLE_ITEMS)?;
	let params = named_params! { ":purse": purse.0, ":limit": limit, ":offset": offset };
	let rows = statement.query_map(params, |row| Ok(ItemKey(row.get("key")?)))?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const KEY_STANDINGS: &str = concatcp!(
	"SELECT item.key AS key, item.purse AS purse, item.installation AS installation,
	item.idx AS idx, holding.instance AS instance, holding.state_nonce AS state_nonce,
	holding.moves AS moves, ",
	SPENT,
	" AS spent FROM nft_item AS item
	JOIN nft_holding AS holding ON holding.key = item.key
	WHERE item.purse = :purse AND item.key IN rarray(:keys)"
);

/// Where each of `keys` that holds an NFT in `purse` stands, in one query. A
/// key missing from the answer is not in the purse or holds no NFT.
pub fn key_standings(
	conn: &Connection,
	purse: PurseId,
	keys: &[ItemKey],
) -> Result<HashMap<ItemKey, KeyStanding>, DbError> {
	let mut statement = conn.prepare_cached(KEY_STANDINGS)?;
	let params = named_params! { ":purse": purse.0, ":keys": key_array(keys) };
	let rows = statement.query_map(params, key_standing_from_row)?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const MOVING_KEYS: &str = concatcp!(
	"SELECT DISTINCT spent.key AS key FROM nft_consumption AS spent
	JOIN durable_tx AS tx ON tx.id = spent.tx
	WHERE spent.kind = 'INPUT' AND tx.status IN ",
	LIVE_STATUSES,
	" AND spent.key IN rarray(:keys)"
);

/// Those of `keys` that a live transaction moves, whether the key is ours or
/// one imported from a cheque.
pub fn moving_keys(conn: &Connection, keys: &[ItemKey]) -> Result<Vec<ItemKey>, DbError> {
	let mut statement = conn.prepare_cached(MOVING_KEYS)?;
	let key_values: Rc<Vec<Value>> =
		Rc::new(keys.iter().map(|key| Value::Blob(key.0.to_vec())).collect());
	let rows = statement
		.query_map(named_params! { ":keys": key_values }, |row| Ok(ItemKey(row.get("key")?)))?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const INSERT_INPUT: &str =
	"INSERT INTO nft_consumption (key, kind, tx) VALUES (:key, 'INPUT', :tx)";

/// Records that each transaction spends its key.
pub fn insert_inputs(
	tx: &Transaction<'_>,
	inputs: &[(ItemKey, DurableTxId)],
) -> Result<(), DbError> {
	let mut statement = tx.prepare_cached(INSERT_INPUT)?;
	for (key, spender) in inputs {
		statement.execute(named_params! { ":key": key.0, ":tx": spender.0 })?;
	}
	Ok(())
}

const TAG_IN_USE: &str = "SELECT EXISTS (SELECT 1 FROM nft_consumption WHERE handoff_tag = :tag)";

/// Whether any key was handed off under `tag`.
pub fn handoff_tag_in_use(conn: &Connection, tag: &HandoffTag) -> Result<bool, DbError> {
	let mut statement = conn.prepare_cached(TAG_IN_USE)?;
	Ok(statement.query_row(named_params! { ":tag": tag.0 }, |row| row.get(0))?)
}

const INSERT_HANDOFF: &str = "INSERT INTO nft_consumption
	(key, kind, handoff_tag, instance, state_nonce)
	VALUES (:key, 'HANDOFF', :tag, :instance, :state_nonce)";

/// Records that `key` is handed off under `tag`, holding `revision`, the
/// revision the cheque tells the recipient.
pub fn insert_handoff(
	tx: &Transaction<'_>,
	key: &ItemKey,
	revision: Option<InstanceRevision>,
	tag: &HandoffTag,
) -> Result<(), DbError> {
	execute_handoff_insert(tx, INSERT_HANDOFF, key, revision, tag)
}

/// Runs `sql`, which records that `key` is handed off under `tag`.
fn execute_handoff_insert(
	tx: &Transaction<'_>,
	sql: &str,
	key: &ItemKey,
	revision: Option<InstanceRevision>,
	tag: &HandoffTag,
) -> Result<(), DbError> {
	let instance =
		revision.map(|revision| i64::try_from(revision.instance).expect("instance ids fit in i64"));
	let state_nonce =
		revision.map(|revision| i64::try_from(revision.state_nonce).expect("revisions fit in i64"));
	let params = named_params! {
		":key": key.0, ":tag": tag.0, ":instance": instance, ":state_nonce": state_nonce,
	};
	tx.prepare_cached(sql)?.execute(params)?;
	Ok(())
}

const HANDOFF_KEYS: &str = "SELECT item.key AS key, item.purse AS purse,
	item.installation AS installation, item.idx AS idx,
	spent.instance AS instance, spent.state_nonce AS state_nonce
	FROM nft_consumption AS spent JOIN nft_item AS item ON item.key = spent.key
	WHERE spent.kind = 'HANDOFF' AND spent.handoff_tag = :tag ORDER BY item.idx";

/// A key handed off, and what it held then.
pub struct HandedOffKey {
	/// The key.
	pub key: ItemKey,
	/// Where the key sits in the derivation tree.
	pub slot: ItemSlot,
	/// The instance the key held when it was handed off and its revision
	/// there, when the tracker had recorded them.
	pub revision: Option<InstanceRevision>,
}

/// Every key handed off under `tag`, ordered by slot.
pub fn handoff_keys(conn: &Connection, tag: &HandoffTag) -> Result<Vec<HandedOffKey>, DbError> {
	let mut statement = conn.prepare_cached(HANDOFF_KEYS)?;
	let rows = statement.query_map(named_params! { ":tag": tag.0 }, handed_off_key_from_row)?;
	Ok(rows.collect::<Result<_, _>>()?)
}

fn handed_off_key_from_row(row: &Row<'_>) -> rusqlite::Result<HandedOffKey> {
	let (key, slot) = keyed_slot_from_row(row)?;
	let revision = revision_from_row(row)?;
	Ok(HandedOffKey { key, slot, revision })
}

/// The row's `instance` at its `state_nonce`, or `None` when either is null.
fn revision_from_row(row: &Row<'_>) -> rusqlite::Result<Option<InstanceRevision>> {
	let instance: Option<i64> = row.get("instance")?;
	let state_nonce: Option<i64> = row.get("state_nonce")?;
	Ok(instance.zip(state_nonce).map(|(instance, state_nonce)| InstanceRevision {
		instance: u64::try_from(instance).expect("stored instance ids are non-negative"),
		state_nonce: u64::try_from(state_nonce).expect("stored revisions are non-negative"),
	}))
}

const UNCONSUMED_KEYS: &str = "SELECT item.key AS key, item.purse AS purse,
	item.installation AS installation, item.idx AS idx, holding.moves AS moves
	FROM nft_item AS item LEFT JOIN nft_holding AS holding ON holding.key = item.key
	WHERE item.key IN rarray(:keys) AND NOT EXISTS (SELECT 1 FROM nft_consumption AS spent
	LEFT JOIN durable_tx AS tx ON tx.id = spent.tx
	WHERE spent.key = item.key AND (spent.kind = 'HANDOFF' OR tx.status != 'FAILURE'))
	ORDER BY item.key";

/// An item key that nothing consumed.
pub struct UnconsumedItem {
	/// Where the key sits in the derivation tree.
	pub slot: ItemSlot,
	/// Fee-less moves its NFT used, when the tracker recorded a holding.
	pub moves: Option<u16>,
}

/// Each of `keys` that is ours and that nothing consumed, ordered by key. A
/// key is consumed once it is handed off or spent by a transaction that did
/// not fail, landed or not. No holding is needed.
pub fn unconsumed_keys(
	conn: &Connection,
	keys: &[ItemKey],
) -> Result<Vec<(ItemKey, UnconsumedItem)>, DbError> {
	let mut statement = conn.prepare_cached(UNCONSUMED_KEYS)?;
	let rows = statement.query_map(named_params! { ":keys": key_array(keys) }, |row| {
		let (key, slot) = keyed_slot_from_row(row)?;
		Ok((key, UnconsumedItem { slot, moves: row.get("moves")? }))
	})?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const PURSE_OF: &str = "SELECT purse FROM nft_item WHERE key = :key";

/// The purse `key` belongs to, if it is one of ours.
pub fn purse_of(conn: &Connection, key: &ItemKey) -> Result<Option<PurseId>, DbError> {
	let mut statement = conn.prepare_cached(PURSE_OF)?;
	Ok(statement
		.query_row(named_params! { ":key": key.0 }, |row| row.get("purse"))
		.optional()?
		.map(PurseId))
}

const ITEM_KEYS: &str = "SELECT key FROM nft_item";

/// Every item key, now and after each change.
pub fn observe_item_keys(db: &Db) -> BoxStream<'static, Result<Vec<ItemKey>, DbError>> {
	db.observe(ITEM_KEYS, |statement| statement.query_map([], |row| Ok(ItemKey(row.get("key")?))))
}

const UPSERT_HOLDING: &str = "INSERT INTO nft_holding
	(key, collection, item, instance, state_nonce, moves)
	VALUES (:key, :collection, :item, :instance, :state_nonce, :moves)
	ON CONFLICT (key) DO UPDATE SET collection = excluded.collection, item = excluded.item,
		instance = excluded.instance, state_nonce = excluded.state_nonce, moves = excluded.moves";

/// Records that `key` holds `holding`. The instance is stored as the
/// bit pattern of an `i64`, since SQLite integers are signed.
pub fn upsert_holding(
	tx: &Transaction<'_>,
	key: &ItemKey,
	holding: &TrackedHolding,
) -> Result<(), DbError> {
	let held = &holding.item;
	tx.prepare_cached(UPSERT_HOLDING)?.execute(named_params! {
		":key": key.0,
		":collection": held.collection,
		":item": held.item,
		":instance": i64::try_from(held.instance).expect("instance ids fit in i64"),
		":state_nonce": i64::try_from(holding.state_nonce).expect("revisions fit in i64"),
		":moves": holding.moves,
	})?;
	Ok(())
}

const INSERT_RECOVERED_HOLDING: &str = "INSERT INTO nft_holding (key, collection, item, instance)
	VALUES (:key, :collection, :item, :instance) ON CONFLICT (key) DO NOTHING";

/// Records what backup recovery found at each key, without the revision and
/// the fee-less moves, which the tracker adds. Keeps what is already recorded
/// for a key, which the tracker read at a later block.
pub fn insert_recovered_holdings(
	tx: &Transaction<'_>,
	holdings: &[(ItemKey, HeldItem)],
) -> Result<(), DbError> {
	let mut statement = tx.prepare_cached(INSERT_RECOVERED_HOLDING)?;
	for (key, held) in holdings {
		statement.execute(named_params! {
			":key": key.0,
			":collection": held.collection,
			":item": held.item,
			":instance": i64::try_from(held.instance).expect("instance ids fit in i64"),
		})?;
	}
	Ok(())
}

const DELETE_HOLDING: &str = "DELETE FROM nft_holding WHERE key = :key";

/// Records that `key` holds nothing.
pub fn delete_holding(tx: &Transaction<'_>, key: &ItemKey) -> Result<(), DbError> {
	tx.prepare_cached(DELETE_HOLDING)?.execute(named_params! { ":key": key.0 })?;
	Ok(())
}

fn key_standing_from_row(row: &Row<'_>) -> rusqlite::Result<(ItemKey, KeyStanding)> {
	let key = ItemKey(row.get("key")?);
	if row.get("spent")? {
		return Ok((key, KeyStanding::Spent));
	}
	let (_, slot) = keyed_slot_from_row(row)?;
	let revision = revision_from_row(row)?;
	Ok((key, KeyStanding::Idle { revision, slot, moves: row.get("moves")? }))
}

/// `keys` as the value of an `rarray` parameter.
fn key_array(keys: &[ItemKey]) -> Rc<Vec<Value>> {
	Rc::new(keys.iter().map(|key| Value::Blob(key.0.to_vec())).collect())
}

fn keyed_slot_from_row(row: &Row<'_>) -> rusqlite::Result<(ItemKey, ItemSlot)> {
	let slot = ItemSlot {
		purse: PurseId(row.get("purse")?),
		installation: InstallationId(row.get("installation")?),
		index: ItemIndex(row.get("idx")?),
	};
	Ok((ItemKey(row.get("key")?), slot))
}

fn purse_record(row: &Row<'_>) -> rusqlite::Result<PurseRecord> {
	Ok(PurseRecord {
		id: PurseId(row.get("id")?),
		name: row.get("name")?,
		tag: PurseTag(row.get("tag")?),
	})
}
