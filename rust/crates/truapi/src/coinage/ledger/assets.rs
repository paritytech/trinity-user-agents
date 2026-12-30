//! The coins and entries the layer knows, by their derivation indices.

use std::collections::BTreeMap;

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, Transaction, named_params};

use super::{
	chain_reads::{CoinOnChain, CoinRead, EntryRead},
	observations::{FirstSeen, record_coin_read, record_entry_read},
};
use crate::{
	chain::HashAndNumber,
	coinage::{
		Exponent, PurseId,
		queries::{decode, rows},
	},
	installation::InstallationId,
	store::DbError,
};

/// One holding the layer tracks, named by its derivation indices, never by
/// its account or member key. The database does not hold the account of an asset
/// that this layer derived, so a copy of it does not link the account to
/// transactions.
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
///
/// The core database stores the name of the variant, so a variant must not be
/// renamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::IntoStaticStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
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

/// The assets that a scan found at one block, each with the value it read.
#[derive(Clone)]
pub struct FoundAssets {
	/// The block the scan read.
	pub at: HashAndNumber,
	/// The coins.
	pub coins: Vec<(Asset, CoinOnChain)>,
	/// The entries.
	pub entries: Vec<(AssetRecord, EntryRead)>,
}

impl FoundAssets {
	/// Whether there is nothing to record.
	pub fn is_empty(&self) -> bool {
		self.coins.is_empty() && self.entries.is_empty()
	}
}

/// Every coin and entry the layer knows whose exponent is known, by asset.
///
/// The output of a claim has no exponent until the peer's coin is on chain, and
/// it is left out until then. So it counts in no balance and nothing selects it.
pub fn all_assets(conn: &Connection) -> Result<BTreeMap<Asset, AssetRecord>, DbError> {
	let query = r#"
		SELECT asset, exponent
		FROM coinage_asset
		WHERE exponent IS NOT NULL
	"#;
	rows(conn, query, |row| {
		let asset: Asset = decode(row, 0)?;
		Ok((asset, AssetRecord { asset, exponent: row.get(1)? }))
	})
}

/// Records the assets a scan found, under their own installations and with the
/// values it read, so that they count before the next block is observed.
///
/// An asset whose exponent the ledger already knows keeps what is stored for it.
/// No counter advances. The caller creates each purse that has no row yet in the same
/// transaction, with [`create_recovered_purse`](super::create_recovered_purse). Otherwise
/// [`create_purse`](super::create_purse) could give its identifier to a new purse.
pub fn record_found_assets(
	tx: &Transaction<'_>,
	found: &FoundAssets,
	now: u64,
	page_size: u32,
) -> Result<(), DbError> {
	let at = FirstSeen { block: found.at.number, at: now };
	for (asset, coin) in &found.coins {
		if insert_unless_known(tx, asset, coin.exponent)? {
			record_coin_read(tx, asset, Ok(CoinRead::Present(*coin)), at)?;
		}
	}
	for (record, read) in &found.entries {
		if insert_unless_known(tx, &record.asset, record.exponent)? {
			record_entry_read(tx, &record.asset, Ok(*read), at, page_size)?;
		}
	}
	Ok(())
}

/// Sets the exponent of `asset`, which was allocated without one. Leaves one that
/// is set already.
pub fn set_missing_exponent(
	tx: &Transaction<'_>,
	asset: &Asset,
	exponent: Exponent,
) -> Result<(), DbError> {
	tx.execute(
		r#"
			UPDATE coinage_asset
			SET exponent = :exponent
			WHERE asset = :asset
				AND exponent IS NULL
		"#,
		named_params! { ":asset": asset.encode(), ":exponent": exponent },
	)?;
	Ok(())
}

/// Replaces the exponent of `asset` by the one that the chain shows at its account.
pub fn change_exponent(
	tx: &Transaction<'_>,
	asset: &Asset,
	exponent: Exponent,
) -> Result<(), DbError> {
	tx.execute(
		r#"
			UPDATE coinage_asset
			SET exponent = :exponent
			WHERE asset = :asset
		"#,
		named_params! { ":asset": asset.encode(), ":exponent": exponent },
	)?;
	Ok(())
}

/// Records an asset the ledger does not hold yet. `exponent` is none while the
/// value of the asset is not known.
pub fn insert_asset(
	tx: &Transaction<'_>,
	asset: &Asset,
	exponent: Option<Exponent>,
) -> Result<(), DbError> {
	tx.execute(
		r#"
			INSERT INTO coinage_asset (asset, exponent)
			VALUES (:asset, :exponent)
		"#,
		named_params! { ":asset": asset.encode(), ":exponent": exponent },
	)?;
	Ok(())
}

/// Records `asset` with `exponent` unless the ledger already knows its exponent.
/// Returns whether it recorded anything.
fn insert_unless_known(
	tx: &Transaction<'_>,
	asset: &Asset,
	exponent: Exponent,
) -> Result<bool, DbError> {
	let changed = tx.execute(
		r#"
			INSERT INTO coinage_asset (asset, exponent)
			VALUES (:asset, :exponent)
			ON CONFLICT (asset) DO UPDATE
			SET exponent = excluded.exponent
			WHERE coinage_asset.exponent IS NULL
		"#,
		named_params! { ":asset": asset.encode(), ":exponent": exponent },
	)?;
	Ok(changed > 0)
}
