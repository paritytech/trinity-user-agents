//! What the core reads from each of a stack's chains, and where the core
//! database keeps it for [`StackServices::chain_config`].
//!
//! [`StackServices::chain_config`]: super::StackServices::chain_config

use std::collections::BTreeMap;

use parity_scale_codec::{Decode, Encode};
use rusqlite::Connection;

use super::host_chain::HostChain;
use crate::store::{Db, DbError};

/// A value the core reads from each of a stack's chains, and keeps in the
/// core database by chain id and genesis hash.
///
/// A kept value that no longer decodes, as after the type changes shape,
/// counts as none and is logged. The core can ask the chain again, and the
/// next [`Self::store`] replaces it.
#[async_trait::async_trait]
pub trait ChainProperty: Encode + Decode + PartialEq + Send + 'static {
	/// The name the core database keeps the value under.
	const NAME: &'static str;

	/// The values `db` keeps for `chains`, by chain id.
	///
	/// A chain whose value was read when it had another genesis hash, as
	/// before it restarted from genesis, has none.
	async fn stored(db: &Db, chains: &[HostChain]) -> Result<BTreeMap<String, Self>, DbError> {
		let chains = chains.to_vec();
		db.read(move |conn| {
			let mut values = BTreeMap::new();
			for chain in chains {
				if let Some(value) = stored_for(conn, &chain)? {
					values.insert(chain.chain_id, value);
				}
			}
			Ok(values)
		})
		.await
	}

	/// Replaces the value `db` keeps for `chain` with `value`.
	///
	/// `None` removes it. Answers whether that differs from what it kept for
	/// the chain's current genesis hash.
	async fn store(db: &Db, chain: &HostChain, value: Option<Self>) -> Result<bool, DbError> {
		let chain = chain.clone();
		db.write(move |tx| {
			let changed = stored_for(tx, &chain)? != value;
			tx.execute(
				r#"
				DELETE FROM chain_properties
				WHERE chain_id = ?1 AND property = ?2
				"#,
				rusqlite::params![chain.chain_id, Self::NAME],
			)?;
			if let Some(value) = value {
				tx.execute(
					r#"
					INSERT INTO chain_properties (chain_id, property, genesis_hash, value)
					VALUES (?1, ?2, ?3, ?4)
					"#,
					rusqlite::params![
						chain.chain_id,
						Self::NAME,
						&chain.genesis_hash[..],
						value.encode()
					],
				)?;
			}
			Ok(changed)
		})
		.await
	}
}

/// The value of `P` kept for `chain` under its current genesis hash, read in
/// the caller's transaction.
fn stored_for<P: ChainProperty>(
	conn: &Connection,
	chain: &HostChain,
) -> rusqlite::Result<Option<P>> {
	use parity_scale_codec::DecodeAll;
	use rusqlite::OptionalExtension;

	let bytes: Option<Vec<u8>> = conn
		.query_row(
			r#"
			SELECT value
			FROM chain_properties
			WHERE chain_id = ?1 AND property = ?2 AND genesis_hash = ?3
			"#,
			rusqlite::params![chain.chain_id, P::NAME, &chain.genesis_hash[..]],
			|row| row.get(0),
		)
		.optional()?;
	let value = bytes.and_then(|bytes| {
		P::decode_all(&mut bytes.as_slice())
			.inspect_err(|error| {
				tracing::warn!(
					"the stored {} of chain {} does not decode and counts as none: {error}",
					P::NAME,
					chain.chain_id,
				);
			})
			.ok()
	});
	Ok(value)
}

#[cfg(test)]
mod tests;
