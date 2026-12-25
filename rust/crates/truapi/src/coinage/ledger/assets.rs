//! The coins and entries the layer knows, by their derivation indices.

use std::collections::{BTreeMap, BTreeSet};

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, Transaction, named_params};

use super::{
	observations::{BlockRef, ReadOutcome, record_first_read},
	purses::ensure_recovered_purse,
};
use crate::{
	coinage::{
		Exponent, PurseId,
		queries::{decode, rows},
	},
	installation::InstallationId,
	store::DbError,
};

/// One holding the layer tracks, named by its derivation indices, never by
/// its account or member key (C1 invariant 6).
#[derive(
	Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode, uniffi::Enum,
)]
pub enum Asset {
	/// A coin this layer derived.
	Coin {
		/// The purse it belongs to.
		purse: PurseId,
		/// The installation it was allocated under.
		installation: InstallationId,
		/// Its index within the purse and installation.
		index: u32,
	},
	/// A recycler entry this layer derived.
	Entry {
		/// The purse it belongs to.
		purse: PurseId,
		/// The installation it was allocated under.
		installation: InstallationId,
		/// Its index within the purse and installation.
		index: u32,
	},
	/// A coin a peer sent, which has no index here and is only ever the
	/// input of its import.
	PeerCoin([u8; 32]),
}

impl Asset {
	/// Whether this is a recycler entry.
	pub fn is_entry(&self) -> bool {
		matches!(self, Self::Entry { .. })
	}

	/// The purse a coin or entry of this layer belongs to; none for a peer's
	/// coin.
	pub fn purse(&self) -> Option<PurseId> {
		match self {
			Self::Coin { purse, .. } | Self::Entry { purse, .. } => Some(*purse),
			Self::PeerCoin(_) => None,
		}
	}

	/// The installation a coin or entry of this layer was allocated under.
	pub fn installation(&self) -> Option<InstallationId> {
		match self {
			Self::Coin { installation, .. } | Self::Entry { installation, .. } => {
				Some(*installation)
			},
			Self::PeerCoin(_) => None,
		}
	}
}

/// Which tree an allocated asset comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum AssetKind {
	/// A coin.
	Coin,
	/// A recycler entry.
	Entry,
}

/// A coin's or entry's identity and its own facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct AssetRecord {
	/// The asset.
	pub asset: Asset,
	/// Its denomination.
	pub exponent: Exponent,
}

/// What `records` are worth together, in cents.
pub fn total_value<'a>(records: impl IntoIterator<Item = &'a AssetRecord>) -> u64 {
	records.into_iter().map(|record| record.exponent.value()).sum()
}

/// Every coin and entry the layer knows, by asset.
pub fn all_assets(conn: &Connection) -> Result<BTreeMap<Asset, AssetRecord>, DbError> {
	let query = r#"
		SELECT record
		FROM coinage_asset
	"#;
	let stored = rows(conn, query, |row| decode::<AssetRecord>(row, 0))?;
	Ok(stored.into_iter().map(|record| (record.asset, record)).collect())
}

/// Records assets a scan found, under their own installations and with the value
/// it read for each at `block`, so that they count before the next block is
/// observed. A purse that the store does not have yet is created for them
/// (invariant 5).
///
/// An asset the ledger already holds keeps what is stored for it. No counter
/// advances.
pub fn record_found_assets(
	tx: &Transaction<'_>,
	block: BlockRef,
	found: &[(AssetRecord, ReadOutcome)],
	now: u64,
	page_size: u32,
) -> Result<(), DbError> {
	for (record, read) in found {
		if insert_if_unknown(tx, record)? {
			record_first_read(tx, record.asset, read, block, now, page_size)?;
		}
	}
	let purses: BTreeSet<PurseId> =
		found.iter().filter_map(|(record, _)| record.asset.purse()).collect();
	purses.into_iter().try_for_each(|purse| ensure_recovered_purse(tx, purse, now))
}

/// Sets the denomination of an import's output to the exponent F1 first
/// observed the claimed coin at (B1): the one asset whose denomination is
/// not known when it is allocated, and that nothing reads for more than a
/// provisional value before its claim can be built.
pub fn set_import_output_exponent(
	tx: &Transaction<'_>,
	output: Asset,
	exponent: Exponent,
) -> Result<(), DbError> {
	let record = AssetRecord { asset: output, exponent };
	tx.execute(
		r#"
			UPDATE coinage_asset
			SET record = :record
			WHERE asset = :asset
		"#,
		named_params! { ":asset": record.asset.encode(), ":record": record.encode() },
	)?;
	Ok(())
}

/// Records an asset the ledger does not hold yet.
pub fn write_asset(tx: &Transaction<'_>, record: &AssetRecord) -> Result<(), DbError> {
	tx.execute(
		r#"
			INSERT INTO coinage_asset (asset, record)
			VALUES (:asset, :record)
		"#,
		named_params! { ":asset": record.asset.encode(), ":record": record.encode() },
	)?;
	Ok(())
}

/// Records `record` if the ledger does not hold its asset yet, and returns
/// whether it recorded it.
fn insert_if_unknown(tx: &Transaction<'_>, record: &AssetRecord) -> Result<bool, DbError> {
	let inserted = tx.execute(
		r#"
			INSERT OR IGNORE INTO coinage_asset (asset, record)
			VALUES (:asset, :record)
		"#,
		named_params! { ":asset": record.asset.encode(), ":record": record.encode() },
	)?;
	Ok(inserted > 0)
}
