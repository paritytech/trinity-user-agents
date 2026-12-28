//! The marks on assets whose secret an export handed out or reserved.

use std::collections::HashMap;

use const_format::concatcp;
use parity_scale_codec::Encode;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, named_params};

use super::Asset;
use crate::{
	coinage::{
		queries::{decode, rows},
		registration,
	},
	store::DbError,
};

/// How far an export came with an asset whose secret it hands out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disclosure {
	/// The export has reserved the asset. The mark is deleted at the next start
	/// unless the export commits it.
	Uncommitted,
	/// The payee may hold the secret. The mark is never deleted.
	Committed {
		/// When the payee's claim of the coin became final, in Unix seconds;
		/// none while it is not.
		claimed_at: Option<u64>,
	},
}

/// Why assets could not be marked as disclosed. Nothing was written.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum MarkError {
	/// The asset is already marked, or an input of a transaction that has not
	/// failed.
	#[error("the asset is already marked or in use")]
	AssetTaken(Asset),
	/// The store failed.
	#[error(transparent)]
	Db(#[from] DbError),
}

const SELECT_DISCLOSURES: &str = r#"
	SELECT asset, committed, claimed_at
	FROM coinage_mark
"#;

const SELECT_DISCLOSURE: &str = concatcp!(
	SELECT_DISCLOSURES,
	r#"
	WHERE asset = :asset
	"#
);

/// Every stored disclosure mark, by asset.
pub fn all_disclosures(conn: &Connection) -> Result<HashMap<Asset, Disclosure>, DbError> {
	let stored =
		rows(conn, SELECT_DISCLOSURES, |row| Ok((decode::<Asset>(row, 0)?, disclosure(row)?)))?;
	Ok(stored.into_iter().collect())
}

/// The asset's disclosure mark, as committed now.
pub fn read_disclosure(conn: &Connection, asset: &Asset) -> Result<Option<Disclosure>, DbError> {
	let mut statement = conn.prepare_cached(SELECT_DISCLOSURE)?;
	let params = named_params! { ":asset": asset.encode() };
	Ok(statement.query_row(params, disclosure).optional()?)
}

/// The disclosure in the columns of [`SELECT_DISCLOSURES`].
fn disclosure(row: &Row<'_>) -> rusqlite::Result<Disclosure> {
	if !row.get::<_, bool>("committed")? {
		return Ok(Disclosure::Uncommitted);
	}
	Ok(Disclosure::Committed { claimed_at: row.get("claimed_at")? })
}

/// Writes uncommitted disclosure marks. Refuses, and writes nothing, when one of
/// `assets` is already marked or held as an input.
///
/// An export can hand out a coin as it is, and then no registration holds the
/// coin. The mark is what keeps another operation from selecting it.
pub fn mark_disclosed(tx: &Transaction<'_>, assets: &[Asset]) -> Result<(), MarkError> {
	if let Some(taken) = find_marked_or_held(tx, assets)? {
		return Err(MarkError::AssetTaken(taken));
	}
	for asset in assets {
		insert_uncommitted_mark(tx, asset)?;
	}
	Ok(())
}

fn insert_uncommitted_mark(tx: &Transaction<'_>, asset: &Asset) -> Result<(), DbError> {
	tx.execute(
		r#"
			INSERT INTO coinage_mark (asset, committed)
			VALUES (:asset, 0)
		"#,
		named_params! { ":asset": asset.encode() },
	)?;
	Ok(())
}

/// The first of `assets` that is already marked or held as an input.
fn find_marked_or_held(conn: &Connection, assets: &[Asset]) -> Result<Option<Asset>, DbError> {
	for asset in assets {
		if read_disclosure(conn, asset)?.is_some() || registration::is_held(conn, asset)? {
			return Ok(Some(*asset));
		}
	}
	Ok(None)
}

/// Makes disclosure marks committed.
pub fn commit_marks(tx: &Transaction<'_>, assets: &[Asset]) -> Result<(), DbError> {
	for asset in assets {
		tx.execute(
			r#"
				UPDATE coinage_mark
				SET committed = 1
				WHERE asset = :asset
			"#,
			named_params! { ":asset": asset.encode() },
		)?;
	}
	Ok(())
}

/// Deletes the marks of `assets` that are not committed; committed ones stay.
pub fn delete_uncommitted_marks(tx: &Transaction<'_>, assets: &[Asset]) -> Result<(), DbError> {
	for asset in assets {
		tx.execute(
			r#"
				DELETE FROM coinage_mark
				WHERE asset = :asset
					AND committed = 0
			"#,
			named_params! { ":asset": asset.encode() },
		)?;
	}
	Ok(())
}

/// Records that the claim of each of `coins`, whose marks are committed, became
/// final at `now`. The time of a claim that is final already stays.
pub fn record_final_claims(tx: &Transaction<'_>, coins: &[Asset], now: u64) -> Result<(), DbError> {
	for coin in coins {
		tx.execute(
			r#"
				UPDATE coinage_mark
				SET claimed_at = :now
				WHERE asset = :asset
					AND committed = 1
					AND claimed_at IS NULL
			"#,
			named_params! { ":asset": coin.encode(), ":now": now },
		)?;
	}
	Ok(())
}

/// Every asset with an uncommitted disclosure mark.
pub fn uncommitted_assets(conn: &Connection) -> Result<Vec<Asset>, DbError> {
	let query = r#"
		SELECT asset
		FROM coinage_mark
		WHERE committed = 0
	"#;
	rows(conn, query, |row| decode::<Asset>(row, 0))
}
