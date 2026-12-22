//! Queries that read the ledger for another phone and store what one sent.

use const_format::concatcp;
use rusqlite::{Connection, Row, Transaction, named_params};

use super::{execute_handoff_insert, keyed_slot_from_row, purse_record, revision_from_row};
use crate::{
	durable::{DomainId, LIVE_STATUSES},
	installation::InstallationId,
	nft::{
		handoff::HandoffTag,
		keys::{ItemIndex, ItemKey},
		ledger::{TransferredHandoff, TransferredIndex},
		purse::{PurseId, PurseRecord},
	},
	store::DbError,
};

const PURSES_EXCEPT_MAIN: &str = r#"
	SELECT id, name, tag
	FROM nft_purse
	WHERE id != :main
	ORDER BY id
"#;

/// Every purse but the main one, which every phone has.
pub fn purses_except_main(conn: &Connection) -> Result<Vec<PurseRecord>, DbError> {
	let mut statement = conn.prepare_cached(PURSES_EXCEPT_MAIN)?;
	let rows = statement.query_map(named_params! { ":main": PurseId::MAIN.0 }, purse_record)?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const HIGHEST_INDICES: &str = r#"
	SELECT purse, installation, MAX(idx) AS highest_index
	FROM nft_item
	GROUP BY purse, installation
	ORDER BY purse, installation
"#;

/// The highest index recorded for each purse and installation with items.
pub fn highest_indices(conn: &Connection) -> Result<Vec<TransferredIndex>, DbError> {
	let mut statement = conn.prepare_cached(HIGHEST_INDICES)?;
	let rows = statement.query_map([], |row| {
		Ok(TransferredIndex {
			purse: PurseId(row.get("purse")?),
			installation: InstallationId(row.get("installation")?),
			highest_index: ItemIndex(row.get("highest_index")?),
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

/// Records each of `purses`. A purse already at its id takes the received
/// name and owner, unless the received one has no owner.
pub fn upsert_received_purses(tx: &Transaction<'_>, purses: &[PurseRecord]) -> Result<(), DbError> {
	let mut statement = tx.prepare_cached(UPSERT_RECEIVED_PURSE)?;
	for purse in purses {
		let PurseRecord { id, name, tag } = purse;
		statement.execute(named_params! { ":id": id.0, ":name": name, ":tag": tag.0 })?;
	}
	Ok(())
}

const RECORDED_INDICES: &str = r#"
	SELECT idx FROM nft_item
	WHERE purse = :purse AND installation = :installation AND idx <= :highest
	ORDER BY idx
"#;

/// The indices recorded for the purse and installation of `up_to`, in order,
/// up to its highest index.
pub fn recorded_indices(conn: &Connection, up_to: &TransferredIndex) -> Result<Vec<u32>, DbError> {
	let mut statement = conn.prepare_cached(RECORDED_INDICES)?;
	let params = named_params! {
		":purse": up_to.purse.0,
		":installation": up_to.installation.0,
		":highest": up_to.highest_index.0,
	};
	let rows = statement.query_map(params, |row| row.get("idx"))?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const INSERT_MISSING_HANDOFF: &str = r#"
	INSERT INTO nft_consumption (key, kind, handoff_tag, instance, state_nonce)
	SELECT :key, 'HANDOFF', :tag, :instance, :state_nonce
	WHERE NOT EXISTS (
		SELECT 1 FROM nft_consumption WHERE key = :key AND kind = 'HANDOFF'
	)
"#;

/// Records that `key` was handed off as `handoff` says, unless a handoff of
/// it is recorded already.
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

/// How many transactions of `domain` are waiting to be sent or not final yet.
pub fn count_live_transactions(conn: &Connection, domain: &DomainId) -> Result<u32, DbError> {
	let mut statement = conn.prepare_cached(LIVE_TRANSACTION_COUNT)?;
	Ok(statement.query_row(named_params! { ":domain": domain.as_str() }, |row| row.get(0))?)
}
