//! Reads what the chain that issues a stack's payment asset says of it, and
//! keeps it in the core database, where [`StackServices::chain_facts`] reads it.
//!
//! [`PaymentAssetReads::run`] reads until it has the facts or a failure that
//! [is permanent](PaymentAssetReadError::is_permanent).

use core::{fmt, time::Duration};

use parity_scale_codec::Encode;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use subxt::{dynamic, ext::scale_decode::DecodeAsType, utils::H256};

use super::{
	StackServices,
	chain_facts::{HeldAsset, Token},
	host_chain::HostChain,
	payment_asset::PaymentAsset,
};
use crate::{
	chain::{ChainHeads, StorageWatchError, WatchedStorage},
	chain_runtime::encode_hex,
	store::{Db, DbError},
};

/// The pallet that holds the payment asset on the chain that runs Coinage,
/// keyed by the asset's location.
const PAID_ASSETS_PALLET: &str = "Assets";

/// How long a read waits before it tries again after a failure that is not
/// permanent.
const RETRY_DELAY: Duration = Duration::from_secs(30);

/// Why the facts of a payment asset could not be read.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum PaymentAssetReadError {
	/// The chain did not answer, answered with a value that does not decode as
	/// the entry's type, or its runtime does not declare the entry the read
	/// needs with the key it reads. Only the first may pass: the other two hold
	/// until the chain's runtime changes.
	#[error(transparent)]
	Chain(#[from] StorageWatchError),
	/// The runtime of the chain that issues the asset has no such pallet.
	#[error("the chain that issues the payment asset has no {pallet} pallet")]
	NoPallet {
		/// The pallet the descriptor names.
		pallet: String,
	},
	/// The chain that issues the asset holds no such asset, or none with a
	/// symbol.
	#[error("{pallet} holds no asset {id} with a symbol")]
	NotIssued {
		/// The pallet the descriptor names.
		pallet: String,
		/// The asset's id in it.
		id: u32,
	},
	/// The asset's symbol is not UTF-8.
	#[error("the payment asset's symbol is not UTF-8")]
	Symbol,
	/// The asset's symbol or decimals are outside the limits [`Token`]
	/// names.
	#[error("the payment asset's symbol or decimals are outside a token's limits")]
	OutsideLimits,
}

impl PaymentAssetReadError {
	/// Whether reading again cannot help.
	///
	/// Every failure is permanent except a chain that did not answer.
	pub fn is_permanent(&self) -> bool {
		match self {
			Self::Chain(StorageWatchError::Chain(_)) => false,
			Self::Chain(
				StorageWatchError::Incompatible { .. } |
				StorageWatchError::KeyEncoding { .. } |
				StorageWatchError::Decode { .. },
			) |
			Self::NoPallet { .. } |
			Self::NotIssued { .. } |
			Self::Symbol |
			Self::OutsideLimits => true,
		}
	}
}

/// What the chain that issues a stack's payment asset says of it that the
/// stack's descriptor does not.
#[derive(PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(Clone, Debug))]
pub struct PaymentAssetFacts {
	/// The index of the issuing pallet in the chain's runtime, which the
	/// asset's location names.
	pub pallet_index: u8,
	/// The asset's symbol and decimals, from its metadata.
	pub token: Token,
}

impl PaymentAssetFacts {
	/// The copy of `asset` a host pays in, as these facts describe it.
	pub fn held_asset(&self, asset: &PaymentAsset) -> HeldAsset {
		HeldAsset {
			asset_id: asset.asset_id,
			token: self.token.clone(),
			pallet: PAID_ASSETS_PALLET.to_owned(),
			key: AssetLocation::new(asset, self.pallet_index).to_string(),
		}
	}
}

/// An XCM `Location` of the one shape a payment asset's copy is keyed by,
/// SCALE-encoded as XCM encodes it. It displays as `0x`-prefixed hex of that
/// encoding, as the apps key it.
#[derive(Encode)]
pub struct AssetLocation {
	parents: u8,
	interior: Junctions,
}

impl AssetLocation {
	/// The location of `asset`, as the chain that runs Coinage keys its copy:
	/// the issuing chain as a sibling parachain, its pallet at
	/// `pallet_index`, and the asset's id in it.
	pub fn new(asset: &PaymentAsset, pallet_index: u8) -> Self {
		Self {
			parents: 1,
			interior: Junctions::X3([
				Junction::Parachain(asset.issuer_para_id),
				Junction::PalletInstance(pallet_index),
				Junction::GeneralIndex(asset.id.into()),
			]),
		}
	}
}

impl fmt::Display for AssetLocation {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(&encode_hex(&self.encode()))
	}
}

/// The `Junctions` of an [`AssetLocation`], under XCM's variant index.
#[derive(Encode)]
enum Junctions {
	#[codec(index = 3)]
	X3([Junction; 3]),
}

/// The XCM `Junction`s an [`AssetLocation`] uses, under XCM's variant
/// indices.
#[derive(Encode)]
enum Junction {
	#[codec(index = 0)]
	Parachain(#[codec(compact)] u32),
	#[codec(index = 4)]
	PalletInstance(u8),
	#[codec(index = 5)]
	GeneralIndex(#[codec(compact)] u128),
}

/// A stack's payment asset with the chain that issues it.
pub struct IssuedPaymentAsset {
	asset: PaymentAsset,
	issuer: HostChain,
}

impl IssuedPaymentAsset {
	/// The payment asset of `services` with the chain that issues it, `None`
	/// when the stack names no payment asset [`PaymentAsset`] describes.
	pub fn of(services: &StackServices) -> Option<Self> {
		let asset = services.payment_asset.clone()?;
		let issuer = services.chains.iter().find(|chain| chain.chain_id == asset.issuer_chain_id);
		Some(Self { issuer: issuer?.clone(), asset })
	}

	/// The payment asset.
	pub fn asset(&self) -> &PaymentAsset {
		&self.asset
	}

	/// Reads the facts from the chain that issues the asset, at its finalized
	/// block.
	///
	/// Fails with [`PaymentAssetReadError::Chain`] for the reasons that
	/// variant names, and with another variant when the chain does not hold the
	/// asset as the descriptor names it, or its metadata gives no [`Token`].
	pub async fn read<C>(&self, chain: &C) -> Result<PaymentAssetFacts, PaymentAssetReadError>
	where
		C: WatchedStorage + ChainHeads + 'static,
	{
		let PaymentAsset { pallet, id, .. } = &self.asset;
		let genesis = H256(self.issuer.genesis_hash);
		let at = chain.finalized_block(genesis).await.map_err(StorageWatchError::from)?;
		let client = chain.client_at(genesis, at).await.map_err(StorageWatchError::from)?;
		let pallet_index = client
			.metadata()
			.pallet_by_name(pallet)
			.ok_or_else(|| PaymentAssetReadError::NoPallet { pallet: pallet.clone() })?
			.call_index();
		let metadata = dynamic::storage::<(u32,), AssetMetadata>(pallet, "Metadata");
		let storage: &dyn WatchedStorage = chain;
		let mut entries = storage.read_entries_at(genesis, at.hash, &metadata, &[(*id,)]).await?;
		let AssetMetadata { symbol, decimals } = entries
			.pop()
			.flatten()
			.filter(|metadata| !metadata.symbol.is_empty())
			.ok_or_else(|| PaymentAssetReadError::NotIssued { pallet: pallet.clone(), id: *id })?;
		let symbol = String::from_utf8(symbol).map_err(|_| PaymentAssetReadError::Symbol)?;
		let token = Token::try_new(symbol, decimals).ok_or(PaymentAssetReadError::OutsideLimits)?;
		Ok(PaymentAssetFacts { pallet_index, token })
	}

	/// The facts `db` holds for this asset, `None` when it holds none read from
	/// its chain, or only facts outside the limits [`Token`] names.
	pub async fn stored_facts(&self, db: &Db) -> Result<Option<PaymentAssetFacts>, DbError> {
		let read_for = self.read_for();
		db.read(move |conn| Ok(stored_facts(conn, &read_for)?)).await
	}

	/// Replaces any facts `db` holds with `facts`, read for this asset, or
	/// with none when `facts` is `None`, and answers whether that differs
	/// from what it held for the asset.
	pub async fn store_facts(
		&self,
		db: &Db,
		facts: Option<PaymentAssetFacts>,
	) -> Result<bool, DbError> {
		let read_for = self.read_for();
		db.write(move |tx| {
			let changed = stored_facts(tx, &read_for)? != facts;
			tx.execute(DELETE_FACTS, [])?;
			if let Some(facts) = facts {
				tx.execute(
					STORE_FACTS,
					rusqlite::params![
						read_for,
						facts.pallet_index,
						facts.token.symbol(),
						facts.token.decimals(),
					],
				)?;
			}
			Ok(changed)
		})
		.await
	}

	/// What facts read for this asset are kept under. It changes with the
	/// asset and with the `cache_key` of its chain, so facts read from a chain
	/// that restarted are never taken for the chain that runs now.
	fn read_for(&self) -> String {
		let Self { asset, issuer } = self;
		format!("{} {}:{}:{}", issuer.cache_key, asset.pallet, asset.id, asset.issuer_para_id)
	}
}

const DELETE_FACTS: &str = r#"
	DELETE FROM payment_asset_facts
"#;

const STORE_FACTS: &str = r#"
	INSERT INTO payment_asset_facts (read_for, pallet_index, symbol, decimals)
	VALUES (?1, ?2, ?3, ?4)
"#;

const STORED_FACTS: &str = r#"
	SELECT pallet_index, symbol, decimals
	FROM payment_asset_facts
	WHERE read_for = ?1
"#;

/// The facts stored under `read_for`, read in the caller's transaction. A row
/// outside the limits [`Token`] names counts as none.
fn stored_facts(conn: &Connection, read_for: &str) -> rusqlite::Result<Option<PaymentAssetFacts>> {
	use rusqlite::OptionalExtension;

	conn.query_row(STORED_FACTS, [read_for], |row| {
		let Some(token) = Token::try_new(row.get(1)?, row.get(2)?) else {
			return Ok(None);
		};
		Ok(Some(PaymentAssetFacts { pallet_index: row.get(0)?, token }))
	})
	.optional()
	.map(Option::flatten)
}

/// What a read keeps of an asset's `AssetMetadata`.
#[derive(DecodeAsType)]
struct AssetMetadata {
	symbol: Vec<u8>,
	decimals: u8,
}

/// What reading a payment asset's facts reads from and writes to.
pub struct PaymentAssetReads<C> {
	/// The chains, by genesis hash, whose clock a read waits on before it
	/// tries again.
	pub chain: C,
	/// The core database the facts are kept in.
	pub db: Db,
}

impl<C> PaymentAssetReads<C>
where
	C: WatchedStorage + ChainHeads + 'static,
{
	/// Reads the facts of `asset`, the payment asset of the services the host
	/// launched with, and keeps them in the database.
	///
	/// Reads again every thirty seconds after a failure that is not
	/// [permanent](PaymentAssetReadError::is_permanent). After a permanent one,
	/// such as the chain saying it does not hold the asset as the descriptor
	/// names it, the read gives up, logging why, and keeps no facts, so
	/// [`StackServices::chain_facts`] gives only those the build ships. Calls
	/// `changed` once what it kept differs from what the database held for the
	/// asset. A failed write to the database is logged.
	pub async fn run(self, asset: IssuedPaymentAsset, changed: impl FnOnce()) {
		let facts = loop {
			match asset.read(&self.chain).await {
				Ok(facts) => break Some(facts),
				Err(error) if error.is_permanent() => {
					tracing::warn!("the payment asset's facts cannot be read: {error}");
					break None;
				},
				Err(error) => {
					tracing::info!("reading the payment asset's facts again later: {error}");
					self.chain.timer().sleep(RETRY_DELAY).await;
				},
			}
		};
		match asset.store_facts(&self.db, facts).await {
			Ok(true) => changed(),
			Ok(false) => {},
			Err(error) => tracing::warn!("the payment asset's facts cannot be kept: {error}"),
		}
	}
}

#[cfg(test)]
mod tests;
