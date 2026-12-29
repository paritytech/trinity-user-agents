//! The secrets of the peer coins that imports claim. A secret is deleted once
//! its claim has ended.
//!
//! Each secret is filed under the operation that claims it, next to the coin's
//! account. A second claim of the same coin has an entry of its own, so the
//! end of an old claim never deletes the secret a new one needs.

use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use crate::{
	coinage::{CoinSecret, PeerCoin, operation::OpKey, queries::rows},
	store::DbError,
};

/// Stores the secrets of the peer coins that `claim` takes, by account.
pub fn store_peer_secrets(
	tx: &Transaction<'_>,
	claim: &OpKey,
	coins: &[PeerCoin],
) -> Result<(), DbError> {
	for coin in coins {
		tx.execute(
			r#"
				INSERT OR REPLACE INTO coinage_peer_secret (
					account, operation_scope, operation_id, secret
				)
				VALUES (:account, :scope, :id, :secret)
			"#,
			named_params! {
				":account": coin.account(),
				":scope": claim.scope,
				":id": claim.id,
				":secret": coin.secret().as_bytes().as_slice(),
			},
		)?;
	}
	Ok(())
}

/// The secret stored for `claim` of the peer coin at `account`.
pub fn read_peer_secret(
	conn: &Connection,
	claim: &OpKey,
	account: &[u8; 32],
) -> Result<Option<CoinSecret>, DbError> {
	let secret: Option<[u8; 64]> = conn
		.query_row(
			r#"
				SELECT secret
				FROM coinage_peer_secret
				WHERE account = :account
					AND operation_scope = :scope
					AND operation_id = :id
			"#,
			named_params! { ":account": account, ":scope": claim.scope, ":id": claim.id },
			|row| row.get(0),
		)
		.optional()?;
	Ok(secret.map(CoinSecret::from))
}

/// Every claim whose secret is stored, with the account of the coin it takes.
pub fn stored_peer_claims(conn: &Connection) -> Result<Vec<(OpKey, [u8; 32])>, DbError> {
	let query = r#"
		SELECT operation_scope, operation_id, account
		FROM coinage_peer_secret
	"#;
	rows(conn, query, |row| {
		let claim = OpKey { scope: row.get(0)?, id: row.get(1)? };
		Ok((claim, row.get(2)?))
	})
}

/// Deletes the secrets of the claims in `ended`, each given with the account of
/// the coin it claimed.
pub fn delete_peer_secrets(
	tx: &Transaction<'_>,
	ended: &[(OpKey, [u8; 32])],
) -> Result<(), DbError> {
	for (claim, account) in ended {
		tx.execute(
			r#"
				DELETE FROM coinage_peer_secret
				WHERE account = :account
					AND operation_scope = :scope
					AND operation_id = :id
			"#,
			named_params! { ":account": account, ":scope": claim.scope, ":id": claim.id },
		)?;
	}
	Ok(())
}
