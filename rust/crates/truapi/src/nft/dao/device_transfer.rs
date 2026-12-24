//! Queries that read the ledger for the next phone, and that store what the
//! previous phone sent.

use const_format::concatcp;
use rusqlite::{Connection, Row, Transaction, named_params};

use super::{execute_handoff_insert, keyed_slot_from_row, purse_record, revision_from_row};
use crate::{
	durable::{DomainId, LIVE_STATUSES},
	installation::InstallationId,
	nft::{
		handoff::HandoffTag,
		keys::{ItemIndex, ItemKey},
		ledger::{HighestItemIndex, TransferredHandoff, TransferredPurse},
		purse::{PurseId, PurseRecord},
	},
	store::DbError,
};

const PURSES: &str = "SELECT id, name, tag FROM nft_purse ORDER BY id";

/// Every purse, the main one included.
pub fn purses(conn: &Connection) -> Result<Vec<PurseRecord>, DbError> {
	let mut statement = conn.prepare_cached(PURSES)?;
	let rows = statement.query_map([], purse_record)?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const HIGHEST_ITEM_INDICES: &str = r#"
	SELECT installation, MAX(idx) AS highest_index
	FROM nft_item
	WHERE purse = :purse
	GROUP BY installation
	ORDER BY installation
"#;

/// The highest index in `purse` under each installation that has items there.
pub fn highest_item_indices(
	conn: &Connection,
	purse: PurseId,
) -> Result<Vec<HighestItemIndex>, DbError> {
	let mut statement = conn.prepare_cached(HIGHEST_ITEM_INDICES)?;
	let rows = statement.query_map(named_params! { ":purse": purse.0 }, |row| {
		Ok(HighestItemIndex {
			installation: InstallationId(row.get("installation")?),
			index: ItemIndex(row.get("highest_index")?),
		})
	})?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const HANDOFFS: &str = r#"
	SELECT item.key AS key, item.purse AS purse, item.installation AS installation,
		item.idx AS idx, spent.handoff_tag AS handoff_tag,
		spent.instance AS instance, spent.state_nonce AS state_nonce
	FROM nft_consumption AS spent
	JOIN nft_item AS item ON item.key = spent.key
	WHERE spent.kind = 'HANDOFF'
	ORDER BY spent.rowid
"#;

/// Every handed-off item, oldest handoff first.
pub fn handoffs(conn: &Connection) -> Result<Vec<TransferredHandoff>, DbError> {
	let mut statement = conn.prepare_cached(HANDOFFS)?;
	let rows = statement.query_map([], transferred_handoff)?;
	Ok(rows.collect::<Result<_, _>>()?)
}

fn transferred_handoff(row: &Row<'_>) -> rusqlite::Result<TransferredHandoff> {
	let (_, slot) = keyed_slot_from_row(row)?;
	let tag = HandoffTag(row.get("handoff_tag")?);
	Ok(TransferredHandoff { slot, tag, revision: revision_from_row(row)? })
}

const UPSERT_RECEIVED_PURSE: &str = r#"
	INSERT INTO nft_purse (id, name, tag)
	VALUES (:id, :name, :tag)
	ON CONFLICT (id) DO UPDATE SET name = excluded.name, tag = excluded.tag
	WHERE excluded.tag != x''
"#;

/// Records each of `purses`. A purse that already exists gets the received name
/// and owner, unless the received purse has no owner.
pub fn upsert_received_purses(
	tx: &Transaction<'_>,
	purses: &[TransferredPurse],
) -> Result<(), DbError> {
	let mut statement = tx.prepare_cached(UPSERT_RECEIVED_PURSE)?;
	for purse in purses {
		let PurseRecord { id, name, tag } = &purse.record;
		statement.execute(named_params! { ":id": id.0, ":name": name, ":tag": tag.0 })?;
	}
	Ok(())
}

const INSERT_MISSING_HANDOFF: &str = r#"
	INSERT INTO nft_consumption (key, kind, handoff_tag, instance, state_nonce)
	SELECT :key, 'HANDOFF', :tag, :instance, :state_nonce
	WHERE NOT EXISTS (
		SELECT 1 FROM nft_consumption WHERE key = :key AND kind = 'HANDOFF'
	)
"#;

/// Records `handoff`, whose item has the key `key`, unless a handoff of that key
/// is already recorded.
pub fn insert_missing_handoff(
	tx: &Transaction<'_>,
	key: &ItemKey,
	handoff: &TransferredHandoff,
) -> Result<(), DbError> {
	execute_handoff_insert(tx, INSERT_MISSING_HANDOFF, key, handoff.revision, &handoff.tag)
}

const LIVE_TRANSACTION_COUNT: &str = concatcp!(
	r#"
	SELECT COUNT(*)
	FROM durable_tx
	WHERE domain = :domain AND status IN "#,
	LIVE_STATUSES
);

/// How many transactions of `domain` are not final yet, including those not sent
/// yet.
pub fn count_live_transactions(conn: &Connection, domain: &DomainId) -> Result<u32, DbError> {
	let mut statement = conn.prepare_cached(LIVE_TRANSACTION_COUNT)?;
	Ok(statement.query_row(named_params! { ":domain": domain.as_str() }, |row| row.get(0))?)
}
