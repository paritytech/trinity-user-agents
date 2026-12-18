//! Reads what a stack's chains say of its payment asset, and keeps it in the
//! core database, where [`StackServices::chain_config`] reads it.
//!
//! [`PaymentAssetReads::run`] reads until it has the facts or a failure that
//! [is permanent](PaymentAssetReadError::is_permanent).

use core::{fmt, time::Duration};

use parity_scale_codec::{Decode, Encode};
use rusqlite::Connection;
use serde_json::{Map, Value, json};
use subxt::{
	dynamic,
	ext::scale_decode::DecodeAsType,
	storage::Address,
	utils::{H256, Static},
};

use super::{
	StackServices, chain_config::MAX_SYMBOL_BYTES, host_chain::HostChain,
	payment_asset::PaymentAsset,
};
use crate::{
	chain::{ChainHeads, StorageWatchError, WatchedStorage},
	host_logic::funding::DECIMALS_LIMIT,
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
	/// A chain did not answer, answered with a value that does not decode as
	/// the entry's type, or its runtime does not declare an entry the read
	/// needs with the keys it reads. Only the first may pass: the other two
	/// hold until the chain's runtime changes.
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
	/// The asset's symbol or decimals are outside the limits
	/// [`PaymentAssetFacts`] names.
	#[error("the payment asset's symbol or decimals are outside a token's limits")]
	OutsideLimits,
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
	/// Every failure is permanent except a chain that did not answer.
	pub fn is_permanent(&self) -> bool {
		match self {
			Self::Chain(StorageWatchError::Chain(_)) => false,
			Self::Chain(_) => true,
			Self::NoPallet { .. } |
			Self::NotIssued { .. } |
			Self::Symbol |
			Self::OutsideLimits |
			Self::NoCopy { .. } => true,
		}
	}
}

/// What the chains say of a stack's payment asset that its descriptor does
/// not.
///
/// Its symbol is 1 to [`MAX_SYMBOL_BYTES`] bytes long and it has at most
/// [`DECIMALS_LIMIT`] decimals, whether it was read from the chains or from
/// the core database.
#[derive(PartialEq)]
#[cfg_attr(test, derive(Clone, Debug))]
pub struct PaymentAssetFacts {
	/// The index of the issuing pallet in the runtime of the chain that issues
	/// the asset, which the asset's location names.
	pallet_index: u8,
	/// The asset's symbol, from its metadata on the chain that issues it.
	symbol: String,
	/// The number of decimals of its amounts, from the same metadata.
	decimals: u8,
	/// Whether the chain that issues it counts it as sufficient, so an
	/// account holding only this asset exists.
	sufficient_where_issued: bool,
	/// Whether the chain that runs Coinage counts its copy as sufficient.
	sufficient_where_paid: bool,
}

impl PaymentAssetFacts {
	/// Facts within a token's limits.
	///
	/// `None` when the symbol or decimals are outside the limits
	/// [`PaymentAssetFacts`] names.
	pub fn try_new(
		pallet_index: u8,
		symbol: String,
		decimals: u8,
		sufficient_where_issued: bool,
		sufficient_where_paid: bool,
	) -> Option<Self> {
		let fits = (1..=MAX_SYMBOL_BYTES).contains(&symbol.len()) && decimals <= DECIMALS_LIMIT;
		fits.then_some(Self {
			pallet_index,
			symbol,
			decimals,
			sufficient_where_issued,
			sufficient_where_paid,
		})
	}

	/// Writes `asset`, as these facts say of it, into `config`, the entries
	/// of a chain config in the apps' `chains_v2` format, as
	/// [`StackServices::chain_config`] describes. A chain without an entry in
	/// `config` gets nothing.
	pub fn write_into(&self, asset: &PaymentAsset, config: &mut [Map<String, Value>]) {
		let paid: [(&str, Value); 3] = [
			("assetId", AssetLocation::new(asset, self.pallet_index).to_string().into()),
			("palletName", PAID_ASSETS_PALLET.into()),
			("isSufficient", self.sufficient_where_paid.into()),
		];
		let issued: [(&str, Value); 3] = [
			("assetId", asset.id.to_string().into()),
			("palletName", asset.pallet.clone().into()),
			("isSufficient", self.sufficient_where_issued.into()),
		];
		for (kept, type_extras) in [(&asset.paid, paid), (&asset.issued, issued)] {
			let entry = config.iter_mut().find(|entry| {
				entry.get("chainId").and_then(Value::as_str) == Some(kept.chain_id.as_str())
			});
			if let Some(entry) = entry {
				write_asset(entry, kept.asset_id, self, type_extras);
			}
		}
	}
}

/// Writes the asset `asset_id` into `entry`, a chain's entry, with the
/// symbol and decimals of `facts` and `type_extras`.
fn write_asset(
	entry: &mut Map<String, Value>,
	asset_id: u32,
	facts: &PaymentAssetFacts,
	type_extras: [(&str, Value); 3],
) {
	let assets = entry.entry("assets").or_insert_with(|| json!([]));
	if !assets.is_array() {
		*assets = json!([]);
	}
	let assets = assets.as_array_mut().expect("the assets were made a list above");
	let kept =
		|asset: &Value| asset.get("assetId").and_then(Value::as_u64) == Some(asset_id.into());
	let asset = match assets.iter().position(kept) {
		Some(index) => &mut assets[index],
		None => {
			assets.push(json!({ "assetId": asset_id }));
			assets.last_mut().expect("an asset was pushed above")
		},
	};
	let asset = asset
		.as_object_mut()
		.expect("only an object carries an assetId, and the pushed asset is one");
	asset.insert("symbol".to_owned(), facts.symbol.clone().into());
	asset.insert("precision".to_owned(), facts.decimals.into());
	asset.insert("type".to_owned(), "statemine".into());
	let extras = asset.entry("typeExtras").or_insert_with(|| json!({}));
	if !extras.is_object() {
		*extras = json!({});
	}
	let extras = extras.as_object_mut().expect("the type extras were made an object above");
	for (key, value) in type_extras {
		extras.insert(key.to_owned(), value);
	}
}

/// An XCM `Location` of the one shape a payment asset's copy is keyed by,
/// SCALE-encoded as XCM encodes it. It displays as `0x`-prefixed hex of that
/// encoding, as chain configs write it.
#[derive(Clone, Debug, Encode, Decode)]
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
		write!(formatter, "0x{}", hex::encode(self.encode()))
	}
}

/// The `Junctions` of an [`AssetLocation`], under XCM's variant index.
#[derive(Clone, Debug, Encode, Decode)]
enum Junctions {
	#[codec(index = 3)]
	X3([Junction; 3]),
}

/// The XCM `Junction`s an [`AssetLocation`] uses, under XCM's variant
/// indices.
#[derive(Clone, Debug, Encode, Decode)]
enum Junction {
	#[codec(index = 0)]
	Parachain(#[codec(compact)] u32),
	#[codec(index = 4)]
	PalletInstance(u8),
	#[codec(index = 5)]
	GeneralIndex(#[codec(compact)] u128),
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
		let location = AssetLocation::new(asset, pallet_index);
		let copy = read_entry(chain, paying, at.hash, &copy, (Static(location.clone()),))
			.await?
			.ok_or(PaymentAssetReadError::NoCopy { location })?;
		let symbol =
			String::from_utf8(metadata.symbol).map_err(|_| PaymentAssetReadError::Symbol)?;
		PaymentAssetFacts::try_new(
			pallet_index,
			symbol,
			metadata.decimals,
			issued.is_sufficient,
			copy.is_sufficient,
		)
		.ok_or(PaymentAssetReadError::OutsideLimits)
	}

	/// The facts `db` holds for these chains, `None` when it holds none read
	/// from them, or only facts outside the limits [`PaymentAssetFacts`]
	/// names.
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
			tx.execute(DELETE_FACTS, [])?;
			if let Some(facts) = facts {
				tx.execute(
					STORE_FACTS,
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

const DELETE_FACTS: &str = r#"
	DELETE FROM payment_asset_facts
"#;

const STORE_FACTS: &str = r#"
	INSERT INTO payment_asset_facts (
		read_for, pallet_index, symbol, decimals, sufficient_where_issued, sufficient_where_paid
	)
	VALUES (?1, ?2, ?3, ?4, ?5, ?6)
"#;

const STORED_FACTS: &str = r#"
	SELECT pallet_index, symbol, decimals, sufficient_where_issued, sufficient_where_paid
	FROM payment_asset_facts
	WHERE read_for = ?1
"#;

/// The facts stored under `read_for`, read in the caller's transaction. A row
/// outside the limits [`PaymentAssetFacts`] names counts as none.
fn stored_facts(conn: &Connection, read_for: &str) -> rusqlite::Result<Option<PaymentAssetFacts>> {
	use rusqlite::OptionalExtension;

	conn.query_row(STORED_FACTS, [read_for], |row| {
		Ok(PaymentAssetFacts::try_new(
			row.get(0)?,
			row.get(1)?,
			row.get(2)?,
			row.get(3)?,
			row.get(4)?,
		))
	})
	.optional()
	.map(Option::flatten)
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
					self.chain.timer().sleep(RETRY_DELAY).await;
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
