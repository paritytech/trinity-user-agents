//! Reads what a stack's chains say of its payment asset, and keeps it in the
//! core database, where [`StackServices::chain_config`] reads it.
//!
//! [`PaymentAssetReads::run`] reads until it has the facts or a failure that
//! [is permanent](PaymentAssetReadError::is_permanent).

use core::time::Duration;
use std::sync::Arc;

use rusqlite::Connection;
use subxt::{
	dynamic,
	ext::scale_decode::DecodeAsType,
	storage::Address,
	utils::{H256, Static},
};

use super::{
	StackServices,
	host_chain::HostChain,
	payment_asset::{AssetLocation, PAID_ASSETS_PALLET, PaymentAsset, PaymentAssetFacts},
};
use crate::{
	chain::{ChainHeads, StorageWatchError, WatchedStorage},
	store::{Db, DbError},
	time::Timer,
};

/// How long a read waits before it tries again after a failure that is not
/// permanent.
const RETRY_DELAY: Duration = Duration::from_secs(30);

/// Why the facts of a payment asset could not be read.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum PaymentAssetReadError {
	/// A chain did not answer, answered with a value that does not decode as
	/// the entry's type, or its runtime does not declare an entry the read
	/// needs with the keys it reads. Only the last is permanent; the other two
	/// may pass.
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
	/// The chain that runs Coinage holds no copy of the asset.
	#[error("the chain that runs Coinage holds no copy of the payment asset at {location}")]
	NoCopy {
		/// The location the copy would be keyed by.
		location: AssetLocation,
	},
}

impl PaymentAssetReadError {
	/// Whether reading again cannot help.
	///
	/// Every failure is permanent except the two [`Self::Chain`] failures
	/// that may pass.
	pub fn is_permanent(&self) -> bool {
		match self {
			Self::Chain(error) => error.is_permanent(),
			Self::NoPallet { .. } | Self::NotIssued { .. } | Self::Symbol | Self::NoCopy { .. } => {
				true
			},
		}
	}
}

/// A stack's payment asset with the chain that issues it and the chain that
/// runs Coinage.
pub struct PaymentAssetChains {
	asset: PaymentAsset,
	issuing: HostChain,
	paying: HostChain,
}

impl PaymentAssetChains {
	/// The payment asset of `services` with its two chains, `None` when the
	/// stack names no payment asset [`PaymentAsset`] describes.
	pub fn of(services: &StackServices) -> Option<Self> {
		let asset = services.payment_asset.clone()?;
		let chain = |chain_id: &str| {
			services.chains.iter().find(|chain| chain.chain_id == chain_id).cloned()
		};
		Some(Self {
			issuing: chain(&asset.issued.chain_id)?,
			paying: chain(&asset.paid.chain_id)?,
			asset,
		})
	}

	/// Reads the facts from the two chains, each at its finalized block.
	///
	/// Fails with [`PaymentAssetReadError::Chain`] for the reasons that
	/// variant names, and with another variant when a chain answers that it
	/// does not hold the asset as the descriptor names it.
	pub async fn read<C>(&self, chain: &C) -> Result<PaymentAssetFacts, PaymentAssetReadError>
	where
		C: WatchedStorage + ChainHeads + 'static,
	{
		let asset = &self.asset;
		let issuing = H256(self.issuing.genesis_hash);
		let at = chain.finalized_block(issuing).await.map_err(StorageWatchError::from)?;
		let client = chain.client_at(issuing, at).await.map_err(StorageWatchError::from)?;
		let pallet_index = client
			.metadata()
			.pallet_by_name(&asset.pallet)
			.ok_or_else(|| PaymentAssetReadError::NoPallet { pallet: asset.pallet.clone() })?
			.call_index();
		let metadata = dynamic::storage::<(u32,), AssetMetadata>(&asset.pallet, "Metadata");
		let issued = dynamic::storage::<(u32,), AssetDetails>(&asset.pallet, "Asset");
		let not_issued =
			|| PaymentAssetReadError::NotIssued { pallet: asset.pallet.clone(), id: asset.id };
		let metadata = read_entry(chain, issuing, at.hash, &metadata, (asset.id,)).await?;
		let metadata =
			metadata.filter(|metadata| !metadata.symbol.is_empty()).ok_or_else(not_issued)?;
		let issued = read_entry(chain, issuing, at.hash, &issued, (asset.id,))
			.await?
			.ok_or_else(not_issued)?;

		let paying = H256(self.paying.genesis_hash);
		let at = chain.finalized_block(paying).await.map_err(StorageWatchError::from)?;
		let copy = dynamic::storage::<(Static<_>,), AssetDetails>(PAID_ASSETS_PALLET, "Asset");
		let location = asset.location(pallet_index);
		let copy = read_entry(chain, paying, at.hash, &copy, (Static(location.clone()),))
			.await?
			.ok_or(PaymentAssetReadError::NoCopy { location })?;
		Ok(PaymentAssetFacts {
			pallet_index,
			symbol: String::from_utf8(metadata.symbol)
				.map_err(|_| PaymentAssetReadError::Symbol)?,
			decimals: metadata.decimals,
			sufficient_where_issued: issued.is_sufficient,
			sufficient_where_paid: copy.is_sufficient,
		})
	}

	/// The facts `db` holds for these chains, `None` when it holds none read
	/// from them.
	pub async fn stored_facts(&self, db: &Db) -> Result<Option<PaymentAssetFacts>, DbError> {
		let read_for = self.read_for();
		db.read(move |conn| Ok(stored_facts(conn, &read_for)?)).await
	}

	/// Replaces any facts `db` holds with `facts`, read for these chains, or
	/// with none when `facts` is `None`, and answers whether that differs
	/// from what it held for these chains.
	pub async fn store_facts(
		&self,
		db: &Db,
		facts: Option<PaymentAssetFacts>,
	) -> Result<bool, DbError> {
		let read_for = self.read_for();
		db.write(move |tx| {
			let changed = stored_facts(tx, &read_for)? != facts;
			tx.execute("DELETE FROM payment_asset_facts", [])?;
			if let Some(facts) = facts {
				tx.execute(
					"INSERT INTO payment_asset_facts (read_for, pallet_index, symbol, decimals,
						sufficient_where_issued, sufficient_where_paid)
					 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
					rusqlite::params![
						read_for,
						facts.pallet_index,
						facts.symbol,
						facts.decimals,
						facts.sufficient_where_issued,
						facts.sufficient_where_paid,
					],
				)?;
			}
			Ok(changed)
		})
		.await
	}

	/// What facts read over these chains are kept under. It changes with the
	/// asset and with either chain's `cache_key`, so facts read from a chain
	/// that restarted are never taken for the chain that runs now.
	fn read_for(&self) -> String {
		let asset = &self.asset;
		format!(
			"{} {} {}:{}:{}",
			self.issuing.cache_key,
			self.paying.cache_key,
			asset.pallet,
			asset.id,
			asset.issuer_para_id,
		)
	}
}

/// The facts stored under `read_for`, read in the caller's transaction.
fn stored_facts(conn: &Connection, read_for: &str) -> rusqlite::Result<Option<PaymentAssetFacts>> {
	use rusqlite::OptionalExtension;

	conn.query_row(
		"SELECT pallet_index, symbol, decimals, sufficient_where_issued, sufficient_where_paid
		 FROM payment_asset_facts WHERE read_for = ?1",
		[read_for],
		|row| {
			Ok(PaymentAssetFacts {
				pallet_index: row.get(0)?,
				symbol: row.get(1)?,
				decimals: row.get(2)?,
				sufficient_where_issued: row.get(3)?,
				sufficient_where_paid: row.get(4)?,
			})
		},
	)
	.optional()
}

/// The value of the entry `address` names under `key`, at the block `at` of
/// `genesis`. `None` when the entry is absent and has no default.
async fn read_entry<C, A>(
	chain: &C,
	genesis: H256,
	at: H256,
	address: &A,
	key: A::KeyParts,
) -> Result<Option<A::Value>, StorageWatchError>
where
	C: WatchedStorage + 'static,
	A: Address,
	A::KeyParts: Clone,
{
	let storage: &dyn WatchedStorage = chain;
	let mut values = storage.read_entries_at(genesis, at, address, &[key]).await?;
	Ok(values.pop().flatten())
}

/// What a read keeps of an asset's `AssetMetadata`.
#[derive(DecodeAsType)]
struct AssetMetadata {
	symbol: Vec<u8>,
	decimals: u8,
}

/// What a read keeps of an asset's `AssetDetails`.
#[derive(DecodeAsType)]
struct AssetDetails {
	is_sufficient: bool,
}

/// What reading a payment asset's facts reads from and writes to.
pub struct PaymentAssetReads<C> {
	/// The chains, by genesis hash.
	pub chain: C,
	/// The core database the facts are kept in.
	pub db: Db,
	/// The clock a read waits on before it tries again.
	pub timer: Arc<dyn Timer>,
}

impl<C> PaymentAssetReads<C>
where
	C: WatchedStorage + ChainHeads + 'static,
{
	/// Reads the facts of the payment asset over `chains`, the chains of the
	/// services the host launched with, and keeps them in the database.
	///
	/// Reads again every thirty seconds after a failure that is not
	/// [permanent](PaymentAssetReadError::is_permanent). After a permanent one,
	/// such as a chain saying it does not hold the asset as the descriptor
	/// names it, the read gives up, logging why, and keeps no facts, so the
	/// chain config [`StackServices::chain_config`] writes lists the asset as
	/// the host's own config does. Calls `changed` once what it kept differs
	/// from what the database held for these chains, which changes that chain
	/// config. A failed write to the database is logged.
	pub async fn run(self, chains: PaymentAssetChains, changed: impl FnOnce()) {
		let facts = loop {
			match chains.read(&self.chain).await {
				Ok(facts) => break Some(facts),
				Err(error) if error.is_permanent() => {
					tracing::warn!("the payment asset's facts cannot be read: {error}");
					break None;
				},
				Err(error) => {
					tracing::info!("reading the payment asset's facts again later: {error}");
					self.timer.sleep(RETRY_DELAY).await;
				},
			}
		};
		match chains.store_facts(&self.db, facts).await {
			Ok(true) => changed(),
			Ok(false) => {},
			Err(error) => tracing::warn!("the payment asset's facts cannot be kept: {error}"),
		}
	}
}

#[cfg(test)]
mod tests;
