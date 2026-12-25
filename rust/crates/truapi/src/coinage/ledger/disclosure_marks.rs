//! The marks on assets whose secret an export handed out or reserved (B2
//! invariant 2).

use std::collections::HashMap;

use parity_scale_codec::Encode;
use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use super::Asset;
use crate::{
	coinage::{
		queries::{decode, rows},
		registration,
	},
	store::DbError,
};

/// A disclosure mark's phase (invariant 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
	/// Written when an export reserved the asset; deleted at start.
	Uncommitted,
	/// Written once the secret is durable; never deleted.
	Committed,
}

impl Mark {
	/// The phase that the stored `committed` flag stands for.
	fn from_committed(committed: bool) -> Self {
		if committed { Self::Committed } else { Self::Uncommitted }
	}
}

/// What is stored for an asset whose secret an export handed out or reserved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Disclosure {
	/// The mark's phase.
	pub mark: Mark,
	/// When the payee's claim of the coin became final, in Unix seconds.
	pub claimed_at: Option<u64>,
}

/// Every stored disclosure mark, by asset.
pub fn all_disclosures(conn: &Connection) -> Result<HashMap<Asset, Disclosure>, DbError> {
	let query = r#"
		SELECT asset, committed, claimed_at
		FROM coinage_mark
	"#;
	let stored = rows(conn, query, |row| {
		let claimed_at = row.get::<_, Option<i64>>(2)?.map(|at| at as u64);
		Ok((
			decode::<Asset>(row, 0)?,
			Disclosure { mark: Mark::from_committed(row.get(1)?), claimed_at },
		))
	})?;
	Ok(stored.into_iter().collect())
}

/// Writes uncommitted disclosure marks, or returns the first asset that is
/// already marked or held as an input (C1); nothing is written then. For a
/// coin an export hands out as it is, which no registration holds, this is
/// what keeps another operation from selecting it (invariant 2).
pub fn mark_disclosed(
	tx: &Transaction<'_>,
	assets: &[Asset],
) -> Result<Result<(), Asset>, DbError> {
	if let Some(taken) = find_marked_or_held(tx, assets)? {
		return Ok(Err(taken));
	}
	for asset in assets {
		tx.execute(
			r#"
				INSERT INTO coinage_mark (asset, committed)
				VALUES (:asset, 0)
			"#,
			named_params! { ":asset": asset.encode() },
		)?;
	}
	Ok(Ok(()))
}

/// The first of `assets` that is already marked or held as an input.
fn find_marked_or_held(conn: &Connection, assets: &[Asset]) -> Result<Option<Asset>, DbError> {
	for asset in assets {
		if read_mark(conn, asset)?.is_some() || registration::is_held(conn, asset)? {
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

/// Deletes uncommitted disclosure marks; committed ones stay.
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

/// Records that the claim of each of `coins`, which were handed out, became
/// final at `now`. The time of a claim that is final already stays.
pub fn record_final_claims(tx: &Transaction<'_>, coins: &[Asset], now: u64) -> Result<(), DbError> {
	for coin in coins {
		tx.execute(
			r#"
				UPDATE coinage_mark
				SET claimed_at = :now
				WHERE asset = :asset
					AND claimed_at IS NULL
			"#,
			named_params! { ":asset": coin.encode(), ":now": now as i64 },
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

/// The asset's disclosure mark, as committed now.
pub fn read_mark(conn: &Connection, asset: &Asset) -> Result<Option<Mark>, DbError> {
	let committed: Option<bool> = conn
		.query_row(
			r#"
				SELECT committed
				FROM coinage_mark
				WHERE asset = :asset
			"#,
			named_params! { ":asset": asset.encode() },
			|row| row.get(0),
		)
		.optional()?;
	Ok(committed.map(Mark::from_committed))
}
