//! A chain's address prefix, as its runtime declares it, and where the core
//! database keeps it for [`StackServices::chain_config`].
//!
//! [`StackServices::chain_config`]: super::StackServices::chain_config

use std::collections::BTreeMap;

use rusqlite::Connection;

use super::host_chain::HostChain;
use crate::store::{Db, DbError};

/// The prefixes `db` keeps for `chains`, by chain id.
///
/// A chain whose prefix was read when it had another genesis hash, as before
/// it restarted from genesis, has none.
pub async fn stored(db: &Db, chains: &[HostChain]) -> Result<BTreeMap<String, u16>, DbError> {
	let chains = chains.to_vec();
	db.read(move |conn| {
		let mut prefixes = BTreeMap::new();
		for chain in chains {
			if let Some(prefix) = stored_for(conn, &chain)? {
				prefixes.insert(chain.chain_id, prefix);
			}
		}
		Ok(prefixes)
	})
	.await
}

/// Replaces the prefix `db` keeps for `chain` with `prefix`.
///
/// `None` keeps none. Answers whether that differs from what it kept for the
/// chain's current genesis hash.
pub async fn store(db: &Db, chain: &HostChain, prefix: Option<u16>) -> Result<bool, DbError> {
	let chain = chain.clone();
	db.write(move |tx| {
		let changed = stored_for(tx, &chain)? != prefix;
		tx.execute(
			r#"
			DELETE FROM address_prefixes
			WHERE chain_id = ?1
			"#,
			[&chain.chain_id],
		)?;
		if let Some(prefix) = prefix {
			tx.execute(
				r#"
				INSERT INTO address_prefixes (chain_id, genesis_hash, prefix)
				VALUES (?1, ?2, ?3)
				"#,
				rusqlite::params![chain.chain_id, &chain.genesis_hash[..], prefix],
			)?;
		}
		Ok(changed)
	})
	.await
}

/// The prefix kept for `chain` under its current genesis hash, read in the
/// caller's transaction.
fn stored_for(conn: &Connection, chain: &HostChain) -> rusqlite::Result<Option<u16>> {
	use rusqlite::OptionalExtension;

	conn.query_row(
		r#"
		SELECT prefix
		FROM address_prefixes
		WHERE chain_id = ?1 AND genesis_hash = ?2
		"#,
		rusqlite::params![chain.chain_id, &chain.genesis_hash[..]],
		|row| row.get(0),
	)
	.optional()
}

#[cfg(test)]
mod tests;
