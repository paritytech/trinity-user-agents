//! The derivation indices given to fresh assets.

use parity_scale_codec::Encode;
use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use super::assets::{Asset, AssetKind, AssetRecord, write_asset};
use crate::{
	coinage::{Exponent, PurseId, queries::conversion_error},
	installation::{InstallationId, stored_installation_id},
	store::DbError,
};

/// Records one fresh asset per output in `purse` under the current
/// installation, at the next indices, and returns them in order. Indices are
/// never reissued (invariant 4).
pub fn allocate(
	tx: &Transaction<'_>,
	purse: PurseId,
	kind: AssetKind,
	outputs: &[Exponent],
) -> Result<Vec<Asset>, DbError> {
	let installation = stored_installation_id(tx)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
	let counter = AssetCounter { purse, installation, kind };
	let next = counter.read_next_index(tx)?;
	let fresh = counter.fresh_records(next, outputs)?;
	for record in &fresh {
		write_asset(tx, record)?;
	}
	counter.write_next_index(tx, next + outputs.len() as i64)?;
	Ok(fresh.into_iter().map(|record| record.asset).collect())
}

/// The counter of the indices issued for one kind of asset in one purse of one
/// installation.
struct AssetCounter {
	purse: PurseId,
	installation: InstallationId,
	kind: AssetKind,
}

impl AssetCounter {
	/// The first index not issued yet.
	fn read_next_index(&self, conn: &Connection) -> Result<i64, DbError> {
		let next = conn
			.query_row(
				"SELECT next FROM coinage_counter
				 WHERE purse = :purse AND installation = :installation AND kind = :kind",
				named_params! {
					":purse": self.purse.0,
					":installation": self.installation.encode(),
					":kind": self.kind as i64,
				},
				|row| row.get(0),
			)
			.optional()?;
		Ok(next.unwrap_or(0))
	}

	fn write_next_index(&self, tx: &Transaction<'_>, next: i64) -> Result<(), DbError> {
		tx.execute(
			"INSERT INTO coinage_counter (purse, installation, kind, next)
			 VALUES (:purse, :installation, :kind, :next)
			 ON CONFLICT (purse, installation, kind) DO UPDATE SET next = excluded.next",
			named_params! {
				":purse": self.purse.0,
				":installation": self.installation.encode(),
				":kind": self.kind as i64,
				":next": next,
			},
		)?;
		Ok(())
	}

	/// The records of assets with the denominations `outputs`, at the indices
	/// from `first`. Fails once the purse has used every index.
	fn fresh_records(
		&self,
		first: i64,
		outputs: &[Exponent],
	) -> rusqlite::Result<Vec<AssetRecord>> {
		let numbered = (first..).zip(outputs);
		numbered
			.map(|(index, exponent)| {
				let index = u32::try_from(index)
					.map_err(|_| conversion_error(0, "the purse has used every index"))?;
				Ok(AssetRecord { asset: self.asset(index), exponent: *exponent })
			})
			.collect()
	}

	/// The asset at `index` of this counter.
	fn asset(&self, index: u32) -> Asset {
		let Self { purse, installation, kind } = *self;
		match kind {
			AssetKind::Coin => Asset::Coin { purse, installation, index },
			AssetKind::Entry => Asset::Entry { purse, installation, index },
		}
	}
}
