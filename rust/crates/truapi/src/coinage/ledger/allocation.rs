//! The derivation indices given to fresh assets.

use parity_scale_codec::Encode;
use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use super::assets::{Asset, AssetKind, insert_asset};
use crate::{
	coinage::{Exponent, PurseId},
	installation::{InstallationId, stored_installation_id},
	store::DbError,
};

/// Records one fresh asset per output in `purse` under the current
/// installation, at the next indices, and returns them in order. An index is
/// never given out twice.
///
/// Each output is given as its exponent. None is only for the output of a claim
/// whose coin no block has shown yet.
///
/// # Panics
///
/// Panics when the store names no installation, because the core stores one
/// before the layer starts, and when the purse has used every index.
pub fn allocate(
	tx: &Transaction<'_>,
	purse: PurseId,
	kind: AssetKind,
	outputs: &[Option<Exponent>],
) -> Result<Vec<Asset>, DbError> {
	let installation = stored_installation_id(tx)?
		.expect("the core stores an installation id before the layer starts");
	let counter = AssetCounter { purse, installation, kind };
	let next = counter.read_next_index(tx)?;
	let fresh = counter.fresh_assets(next, outputs.len());
	for (asset, exponent) in fresh.iter().zip(outputs) {
		insert_asset(tx, asset, *exponent)?;
	}
	counter.write_next_index(tx, next + outputs.len() as i64)?;
	Ok(fresh)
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
				r#"
					SELECT next
					FROM coinage_counter
					WHERE purse = :purse
						AND installation = :installation
						AND kind = :kind
				"#,
				named_params! {
					":purse": self.purse.0,
					":installation": self.installation.encode(),
					":kind": <&str>::from(self.kind),
				},
				|row| row.get(0),
			)
			.optional()?;
		Ok(next.unwrap_or(0))
	}

	fn write_next_index(&self, tx: &Transaction<'_>, next: i64) -> Result<(), DbError> {
		tx.execute(
			r#"
				INSERT INTO coinage_counter (purse, installation, kind, next)
				VALUES (:purse, :installation, :kind, :next)
				ON CONFLICT (purse, installation, kind) DO UPDATE
				SET next = excluded.next
			"#,
			named_params! {
				":purse": self.purse.0,
				":installation": self.installation.encode(),
				":kind": <&str>::from(self.kind),
				":next": next,
			},
		)?;
		Ok(())
	}

	/// The `count` assets at the indices from `first`.
	fn fresh_assets(&self, first: i64, count: usize) -> Vec<Asset> {
		let indices = (first..).take(count);
		indices
			.map(|index| u32::try_from(index).expect("a purse issues fewer than 2^32 indices"))
			.map(|index| self.asset(index))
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
