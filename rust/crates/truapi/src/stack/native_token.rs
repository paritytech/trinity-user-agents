//! A chain's native token, as the chain's spec names it, and where the core
//! database keeps it for [`StackServices::chain_config`].
//!
//! [`StackServices::chain_config`]: super::StackServices::chain_config

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde_json::{Map, Value};

use super::host_chain::HostChain;
use crate::store::{Db, DbError};

/// The `assetId` the apps' chain configs keep a chain's native token under.
const NATIVE_ASSET_ID: u64 = 0;

/// The most decimals a token can have: a balance is a `u128`, whose largest
/// value has 39 digits.
const MAX_DECIMALS: u8 = 38;

/// The token a chain's balances are in, as the chain's spec names it.
#[derive(PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct NativeToken {
	/// Its symbol, such as `DOT`.
	pub symbol: String,
	/// The number of decimals of its amounts.
	pub decimals: u8,
}

impl NativeToken {
	/// The token that `properties`, a chain spec's properties, names in
	/// `tokenSymbol` and `tokenDecimals`.
	///
	/// A chain with several tokens lists them in arrays, its native token
	/// first, and chain specs may write the decimals as a string. `None` when
	/// either value is missing, the symbol is empty, or the decimals are not
	/// a number up to [`MAX_DECIMALS`].
	pub fn from_properties(properties: &Value) -> Option<Self> {
		let first = |key: &str| match properties.get(key)? {
			Value::Array(values) => values.first(),
			value => Some(value),
		};
		let symbol = first("tokenSymbol")?.as_str().filter(|symbol| !symbol.is_empty())?;
		let decimals: u8 = match first("tokenDecimals")? {
			Value::String(decimals) => decimals.parse().ok()?,
			decimals => u8::try_from(decimals.as_u64()?).ok()?,
		};
		(decimals <= MAX_DECIMALS).then(|| Self { symbol: symbol.to_owned(), decimals })
	}

	/// Writes the token's symbol and decimals into the native asset of
	/// `entry`, a chain's entry in the apps' `chains_v2` format: the asset
	/// with `assetId` 0. Everything else the asset carries, such as its name,
	/// icon and price id, stays. An entry that lists no such asset gets none,
	/// so a chain the app shows no native token for stays that way.
	pub fn write_into(&self, entry: &mut Map<String, Value>) {
		let assets = entry.get_mut("assets").and_then(Value::as_array_mut);
		let native = assets
			.into_iter()
			.flatten()
			.find(|asset| asset.get("assetId").and_then(Value::as_u64) == Some(NATIVE_ASSET_ID));
		if let Some(native) = native.and_then(Value::as_object_mut) {
			native.insert("symbol".to_owned(), self.symbol.clone().into());
			native.insert("precision".to_owned(), self.decimals.into());
		}
	}

	/// The tokens `db` keeps for `chains`, by chain id. A chain whose token
	/// was read when it had another genesis hash, as before it restarted from
	/// genesis, has none.
	pub async fn stored(db: &Db, chains: &[HostChain]) -> Result<BTreeMap<String, Self>, DbError> {
		let chains = chains.to_vec();
		db.read(move |conn| {
			let mut tokens = BTreeMap::new();
			for chain in chains {
				if let Some(token) = stored_for(conn, &chain)? {
					tokens.insert(chain.chain_id, token);
				}
			}
			Ok(tokens)
		})
		.await
	}

	/// Replaces the token `db` keeps for `chain` with `token`, or with none
	/// when `token` is `None`, and answers whether that differs from what it
	/// kept for the chain's current genesis hash.
	pub async fn store(db: &Db, chain: &HostChain, token: Option<Self>) -> Result<bool, DbError> {
		let chain = chain.clone();
		db.write(move |tx| {
			let changed = stored_for(tx, &chain)? != token;
			tx.execute("DELETE FROM native_tokens WHERE chain_id = ?1", [&chain.chain_id])?;
			if let Some(token) = token {
				tx.execute(
					"INSERT INTO native_tokens (chain_id, genesis_hash, symbol, decimals)
					 VALUES (?1, ?2, ?3, ?4)",
					rusqlite::params![
						chain.chain_id,
						&chain.genesis_hash[..],
						token.symbol,
						token.decimals
					],
				)?;
			}
			Ok(changed)
		})
		.await
	}
}

/// The token kept for `chain` under its current genesis hash, read in the
/// caller's transaction.
fn stored_for(conn: &Connection, chain: &HostChain) -> rusqlite::Result<Option<NativeToken>> {
	use rusqlite::OptionalExtension;

	conn.query_row(
		"SELECT symbol, decimals FROM native_tokens WHERE chain_id = ?1 AND genesis_hash = ?2",
		rusqlite::params![chain.chain_id, &chain.genesis_hash[..]],
		|row| Ok(NativeToken { symbol: row.get(0)?, decimals: row.get(1)? }),
	)
	.optional()
}

#[cfg(test)]
mod tests;
