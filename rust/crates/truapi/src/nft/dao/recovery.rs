//! Queries that backup recovery uses to track its progress and to record what
//! it finds.

use futures::stream::BoxStream;
use rusqlite::{Connection, Transaction, named_params};

use crate::{
	installation::InstallationId,
	nft::{
		holding::HeldItem,
		keys::ItemKey,
		purse::{PurseId, PurseTag},
	},
	store::{Db, DbError},
};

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

/// Records that backup recovery must scan `installation`. Does nothing if the
/// installation is already recorded.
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

/// Records that backup recovery has finished scanning `installation`.
pub fn mark_recovery_done(
	tx: &Transaction<'_>,
	installation: InstallationId,
) -> Result<(), DbError> {
	tx.prepare_cached(MARK_RECOVERY_DONE)?
		.execute(named_params! { ":installation": installation.0 })?;
	Ok(())
}

const MARK_ALL_RECOVERIES_PENDING: &str = "UPDATE nft_recovery SET done = 0";

/// Records that backup recovery must scan every recorded installation again.
pub fn mark_all_recoveries_pending(tx: &Transaction<'_>) -> Result<(), DbError> {
	tx.prepare_cached(MARK_ALL_RECOVERIES_PENDING)?.execute([])?;
	Ok(())
}

const PENDING_RECOVERIES: &str =
	"SELECT installation FROM nft_recovery WHERE done = 0 ORDER BY installation";

/// The recorded installations that backup recovery has not finished scanning.
pub fn pending_recoveries(conn: &Connection) -> Result<Vec<InstallationId>, DbError> {
	let mut statement = conn.prepare_cached(PENDING_RECOVERIES)?;
	let rows = statement.query_map([], |row| Ok(InstallationId(row.get("installation")?)))?;
	Ok(rows.collect::<Result<_, _>>()?)
}

const RECOVERY_FINISHED: &str = "SELECT EXISTS (SELECT 1 FROM nft_recovery)
	AND NOT EXISTS (SELECT 1 FROM nft_recovery WHERE done = 0)";

/// Whether backup recovery has finished, now and after each change. It has
/// finished when at least one installation is recorded and none is pending.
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

const INSERT_RECOVERED_HOLDING: &str = r#"
	INSERT INTO nft_holding (key, collection, item, instance)
	VALUES (:key, :collection, :item, :instance)
	ON CONFLICT (key) DO NOTHING
"#;

/// Records what backup recovery found at each key. The holding tracker adds the
/// revision and the fee-less moves later.
///
/// Skips a key that already has a holding. The tracker recorded that one, and
/// read it at a later block.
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
