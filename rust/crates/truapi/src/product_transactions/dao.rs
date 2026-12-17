//! Queries over `product_durable_tx`, which names each ledger row a product
//! registered.

use const_format::concatcp;
use futures::stream::BoxStream;
use rusqlite::{Connection, Row, named_params};
use truapi::latest::DurableTransactionName;

use super::group::ProductTransactionGroupId;
use crate::{
	ProductId,
	durable::{DurableTxId, DurableTxState, LIVE_STATUSES, STATUS_COLUMNS},
	store::{Db, DbError},
};

/// One transaction of a product's group: its key and its ledger state.
pub struct KeyedState {
	/// The product's key for the transaction within its group.
	pub key: String,
	/// The ledger's state of the transaction.
	pub state: DurableTxState,
}

const NAME_TAKEN: &str = r#"
	SELECT EXISTS (
		SELECT 1
		FROM product_durable_tx
		WHERE product = :product
			AND group_id = :group_id
			AND key = :key
	)
"#;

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

const LIVE_COUNT: &str = concatcp!(
	r#"
	SELECT COUNT(*)
	FROM product_durable_tx AS named
	JOIN durable_tx AS tx ON tx.id = named.tx
	WHERE named.product = :product
		AND tx.status IN "#,
	LIVE_STATUSES
);

/// How many of `product`'s transactions are not terminal yet.
pub fn live_count(conn: &Connection, product: &ProductId) -> Result<u32, DbError> {
	let params = named_params! { ":product": product.as_str() };
	Ok(conn.prepare_cached(LIVE_COUNT)?.query_row(params, |row| row.get(0))?)
}

const INSERT: &str = r#"
	INSERT INTO product_durable_tx (product, group_id, key, tx)
	VALUES (:product, :group_id, :key, :tx)
"#;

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

const GROUP: &str = concatcp!(
	r#"
	SELECT
		named.key AS key,
		tx.id AS id,
		tx.tx_hash AS tx_hash,
		tx.attempts AS attempts,
		tx.policy_params AS policy_params,
		tx.give_up_reason AS give_up_reason,
		"#,
	STATUS_COLUMNS,
	r#"
	FROM product_durable_tx AS named
	JOIN durable_tx AS tx ON tx.id = named.tx
	WHERE named.product = :product
		AND named.group_id = :group_id
	ORDER BY tx.id
"#
);

fn keyed_state_from_row(row: &Row<'_>) -> rusqlite::Result<KeyedState> {
	Ok(KeyedState { key: row.get("key")?, state: DurableTxState::from_row(row)? })
}

/// The transactions of `product`'s group `group_id`, in registration order.
pub fn group(
	conn: &Connection,
	product: &ProductId,
	group_id: &str,
) -> Result<Vec<KeyedState>, DbError> {
	let params = named_params! { ":product": product.as_str(), ":group_id": group_id };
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
		let params = named_params! { ":product": product.as_str(), ":group_id": group_id };
		statement.query_map(params, keyed_state_from_row)
	})
}

const GROUP_IDS: &str = r#"
	SELECT group_id
	FROM product_durable_tx
	WHERE product = :product
	GROUP BY group_id
	ORDER BY MIN(tx)
"#;

/// `product`'s group ids, in the order of each group's first transaction.
pub fn group_ids(
	conn: &Connection,
	product: &ProductId,
) -> Result<Vec<ProductTransactionGroupId>, DbError> {
	let params = named_params! { ":product": product.as_str() };
	let mut statement = conn.prepare_cached(GROUP_IDS)?;
	let rows = statement.query_map(params, |row| row.get("group_id"))?;
	Ok(rows.collect::<rusqlite::Result<_>>()?)
}
