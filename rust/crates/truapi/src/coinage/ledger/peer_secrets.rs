//! The secrets of the peer coins that imports claim (G1 invariant 5).
//!
//! Each secret is filed under the operation that claims it, next to the coin's
//! account. A second claim of the same coin has an entry of its own, so the
//! end of an old claim never deletes the secret a new one needs.

use parity_scale_codec::Encode;
use rusqlite::{Connection, OptionalExtension, Transaction, named_params};
use zeroize::Zeroizing;

use crate::{
	coinage::{
		CoinSecret, PeerCoin,
		operation::OpKey,
		queries::{conversion_error, decode, rows},
	},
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
				INSERT OR REPLACE INTO coinage_peer_secret (account, operation, secret)
				VALUES (:account, :operation, :secret)
			"#,
			named_params! {
				":account": coin.account().as_slice(),
				":operation": claim.encode(),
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
	let secret = conn
		.query_row(
			r#"
				SELECT secret
				FROM coinage_peer_secret
				WHERE account = :account
					AND operation = :operation
			"#,
			named_params! { ":account": account.as_slice(), ":operation": claim.encode() },
			coin_secret,
		)
		.optional()?;
	Ok(secret)
}

/// Every claim whose secret is stored, with the account of the coin it takes.
pub fn stored_peer_claims(conn: &Connection) -> Result<Vec<(OpKey, [u8; 32])>, DbError> {
	let query = r#"
		SELECT operation, account
		FROM coinage_peer_secret
	"#;
	rows(conn, query, |row| Ok((decode(row, 0)?, row.get(1)?)))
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
					AND operation = :operation
			"#,
			named_params! { ":account": account.as_slice(), ":operation": claim.encode() },
		)?;
	}
	Ok(())
}

fn coin_secret(row: &rusqlite::Row<'_>) -> rusqlite::Result<CoinSecret> {
	let bytes: Zeroizing<Vec<u8>> = Zeroizing::new(row.get(0)?);
	<[u8; 64]>::try_from(bytes.as_slice())
		.map(CoinSecret::from)
		.map_err(|_| conversion_error(0, "a coin secret is 64 bytes"))
}
