//! A chain's native token, as the chain's spec names it, and where the core
//! database keeps it for [`StackServices::chain_facts`].
//!
//! [`StackServices::chain_facts`]: super::StackServices::chain_facts

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde_json::Value;

use super::{chain_facts::Token, host_chain::HostChain};
use crate::store::{Db, DbError};

/// The token a chain's balances are in, as the chain's spec names it.
#[derive(PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct NativeToken(Token);

impl NativeToken {
	/// The token that `properties`, a chain spec's properties, names in
	/// `tokenSymbol` and `tokenDecimals`.
	///
	/// A chain with several tokens lists them in arrays, its native token
	/// first, and chain specs may write the decimals as a string. `None` when
	/// either value is missing, the decimals are not a number, or the token
	/// is outside the limits [`Token`] names.
	pub fn from_properties(properties: &Value) -> Option<Self> {
		let first = |key: &str| match properties.get(key)? {
			Value::Array(values) => values.first(),
			value => Some(value),
		};
		let symbol = first("tokenSymbol")?.as_str()?;
		let decimals: u8 = match first("tokenDecimals")? {
			Value::String(decimals) => decimals.parse().ok()?,
			decimals => u8::try_from(decimals.as_u64()?).ok()?,
		};
		Token::try_new(symbol.to_owned(), decimals).map(Self)
	}

	/// The tokens `db` keeps for `chains`, by the chain's role.
	///
	/// A chain whose token was read under another cache key, as before it
	/// restarted from genesis or its stack started a new generation, has none.
	pub async fn stored(db: &Db, chains: &[HostChain]) -> Result<BTreeMap<String, Self>, DbError> {
		let chains = chains.to_vec();
		db.read(move |conn| {
			let mut tokens = BTreeMap::new();
			for chain in chains {
				if let Some(token) = stored_for(conn, &chain)? {
					tokens.insert(chain.role, token);
				}
			}
			Ok(tokens)
		})
		.await
	}

	/// Replaces the token `db` keeps for `chain` with `token`.
	///
	/// `None` removes it. Answers whether that differs from what it kept for
	/// the chain's current cache key.
	pub async fn store(db: &Db, chain: &HostChain, token: Option<Self>) -> Result<bool, DbError> {
		let chain = chain.clone();
		db.write(move |tx| {
			let changed = stored_for(tx, &chain)? != token;
			tx.execute(DELETE_TOKEN, [&chain.role])?;
			if let Some(Self(token)) = token {
				tx.execute(
					STORE_TOKEN,
					rusqlite::params![
						chain.role,
						chain.cache_key,
						token.symbol(),
						token.decimals()
					],
				)?;
			}
			Ok(changed)
		})
		.await
	}
}

/// The token kept for `chain` under its current cache key, read in the
/// caller's transaction. A row outside the limits [`Token`] names counts as
/// none.
fn stored_for(conn: &Connection, chain: &HostChain) -> rusqlite::Result<Option<NativeToken>> {
	use rusqlite::OptionalExtension;

	let token = conn
		.query_row(STORED_TOKEN, [&chain.role, &chain.cache_key], |row| {
			Ok(Token::try_new(row.get(0)?, row.get(1)?))
		})
		.optional()?;
	Ok(token.flatten().map(NativeToken))
}

const DELETE_TOKEN: &str = r#"
	DELETE FROM native_tokens
	WHERE role = ?1
"#;

const STORE_TOKEN: &str = r#"
	INSERT INTO native_tokens (role, cache_key, symbol, decimals)
	VALUES (?1, ?2, ?3, ?4)
"#;

const STORED_TOKEN: &str = r#"
	SELECT symbol, decimals
	FROM native_tokens
	WHERE role = ?1 AND cache_key = ?2
"#;

impl From<NativeToken> for Token {
	fn from(NativeToken(token): NativeToken) -> Self {
		token
	}
}

#[cfg(test)]
mod tests;
