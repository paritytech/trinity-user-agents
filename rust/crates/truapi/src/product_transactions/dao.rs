//! Queries over `product_durable_tx`, which names each ledger row a product
//! registered.

use futures::stream::BoxStream;
use rusqlite::{Connection, named_params};
use truapi::latest::DurableTransactionName;

use super::group::ProductTransactionGroupId;
use crate::{
	ProductId,
	durable::{DurableTxId, DurableTxState},
	store::{Db, DbError},
};

/// One transaction of a product's group: its key and its ledger state.
pub struct KeyedState {
	/// The product's key for the transaction within its group.
	pub key: String,
	/// The ledger's state of the transaction.
	pub state: DurableTxState,
}

const NAME_TAKEN: &str = "SELECT EXISTS (SELECT 1 FROM product_durable_tx
	WHERE product = :product AND group_id = :group_id AND key = :key)";

/// Whether `product` already named a transaction `name`.
pub fn name_taken(
	conn: &Connection,
	product: &ProductId,
	name: &DurableTransactionName,
) -> Result<bool, DbError> {
	let params = named_params! {
		":product": product.as_str(), ":group_id": name.group, ":key": name.key,
	};
	Ok(conn.prepare_cached(NAME_TAKEN)?.query_row(params, |row| row.get(0))?)
}

const LIVE_COUNT: &str = concat!(
	"SELECT COUNT(*) FROM product_durable_tx AS named
	JOIN durable_tx AS tx ON tx.id = named.tx
	WHERE named.product = :product AND tx.status IN ",
	live_statuses!()
);

/// How many of `product`'s transactions are not terminal yet.
pub fn live_count(conn: &Connection, product: &ProductId) -> Result<u32, DbError> {
	let params = named_params! { ":product": product.as_str() };
	Ok(conn.prepare_cached(LIVE_COUNT)?.query_row(params, |row| row.get(0))?)
}

const INSERT: &str = "INSERT INTO product_durable_tx (product, group_id, key, tx)
	VALUES (:product, :group_id, :key, :tx)";

/// Names the ledger row `tx` as `product`'s transaction `name`.
pub fn insert(
	conn: &Connection,
	product: &ProductId,
	name: &DurableTransactionName,
	tx: DurableTxId,
) -> Result<(), DbError> {
	let params = named_params! {
		":product": product.as_str(), ":group_id": name.group, ":key": name.key, ":tx": tx.0,
	};
	conn.prepare_cached(INSERT)?.execute(params)?;
	Ok(())
}

const GROUP: &str = concat!(
	"SELECT named.key AS key, tx.id AS id, tx.tx_hash AS tx_hash, tx.attempts AS attempts,
	tx.policy_params AS policy_params, ",
	status_columns!(),
	" FROM product_durable_tx AS named JOIN durable_tx AS tx ON tx.id = named.tx
	WHERE named.product = :product AND named.group_id = :group_id ORDER BY tx.id"
);

fn keyed_state_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<KeyedState> {
	Ok(KeyedState { key: row.get("key")?, state: DurableTxState::from_row(row)? })
}

/// The transactions of `product`'s group `group_id`, in registration order.
pub fn group(
	conn: &Connection,
	product: &ProductId,
	group_id: &ProductTransactionGroupId,
) -> Result<Vec<KeyedState>, DbError> {
	let params = named_params! { ":product": product.as_str(), ":group_id": group_id.as_str() };
	let mut statement = conn.prepare_cached(GROUP)?;
	let rows = statement.query_map(params, keyed_state_from_row)?;
	Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// [`group`], and again after every change to it.
pub fn observe_group(
	db: &Db,
	product: ProductId,
	group_id: ProductTransactionGroupId,
) -> BoxStream<'static, Result<Vec<KeyedState>, DbError>> {
	db.observe(GROUP, move |statement| {
		let params = named_params! { ":product": product.as_str(), ":group_id": group_id.as_str() };
		statement.query_map(params, keyed_state_from_row)
	})
}

const GROUP_IDS: &str = "SELECT group_id FROM product_durable_tx WHERE product = :product
	GROUP BY group_id ORDER BY MIN(tx)";

/// `product`'s group ids, in the order of each group's first transaction.
pub fn group_ids(
	conn: &Connection,
	product: &ProductId,
) -> Result<Vec<ProductTransactionGroupId>, DbError> {
	let params = named_params! { ":product": product.as_str() };
	let mut statement = conn.prepare_cached(GROUP_IDS)?;
	let rows = statement.query_map(params, group_id_from_row)?;
	Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn group_id_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProductTransactionGroupId> {
	let group_id: String = row.get("group_id")?;
	Ok(ProductTransactionGroupId::new(group_id))
}

const FORGET: &str = "DELETE FROM product_durable_tx WHERE product = :product";

/// Removes `product`'s names. Its ledger rows stay, and live ones run on.
pub fn forget(conn: &Connection, product: &ProductId) -> Result<(), DbError> {
	conn.prepare_cached(FORGET)?.execute(named_params! { ":product": product.as_str() })?;
	Ok(())
}
