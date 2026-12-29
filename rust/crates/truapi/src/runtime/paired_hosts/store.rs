//! The paired hosts in the core database, one row for each wallet and
//! statement account.

use const_format::concatcp;
use futures::stream::BoxStream;
use rusqlite::{Connection, OptionalExtension, Row, named_params};

use super::paired_host::PairedHost;
use crate::{
	platform::{PairedSsoPeer, PairingProposalMetadata},
	store::{Db, DbError},
};

const SELECT: &str = r"
	SELECT statement_account_id, encryption_public_key, host_name, host_version,
		platform_type, platform_version, stack, paired_at
	FROM paired_host";

const LIST: &str = concatcp!(
	SELECT,
	r"
	WHERE wallet = :wallet
	ORDER BY paired_at, statement_account_id"
);

const GET: &str = concatcp!(
	SELECT,
	r"
	WHERE wallet = :wallet AND statement_account_id = :statement_account_id"
);

const SAVE: &str = r"
	INSERT OR REPLACE INTO paired_host (wallet, statement_account_id, encryption_public_key,
		host_name, host_version, platform_type, platform_version, stack, paired_at)
	VALUES (:wallet, :statement_account_id, :encryption_public_key, :host_name,
		:host_version, :platform_type, :platform_version, :stack, :paired_at)";

const REMOVE: &str = r"
	DELETE FROM paired_host
	WHERE wallet = :wallet
		AND statement_account_id = :statement_account_id
		AND encryption_public_key = :encryption_public_key";

/// The hosts paired with `wallet`, oldest first.
pub fn list(conn: &Connection, wallet: &[u8; 32]) -> rusqlite::Result<Vec<PairedHost>> {
	conn.prepare_cached(LIST)?
		.query_map(named_params! { ":wallet": wallet }, paired_host)?
		.collect()
}

/// [`list`], now and again after every change to the hosts of `wallet`.
///
/// A list equal to the last one is not sent again. A read that fails is sent
/// as its error, and the stream ends once the database is closed.
pub fn observe_list(
	db: &Db,
	wallet: [u8; 32],
) -> BoxStream<'static, Result<Vec<PairedHost>, DbError>> {
	db.observe(LIST, move |statement| {
		statement.query_map(named_params! { ":wallet": wallet }, paired_host)
	})
}

/// The host `wallet` has paired on `statement_account_id`.
pub fn get(
	conn: &Connection,
	wallet: &[u8; 32],
	statement_account_id: &[u8; 32],
) -> rusqlite::Result<Option<PairedHost>> {
	conn.prepare_cached(GET)?
		.query_row(
			named_params! { ":wallet": wallet, ":statement_account_id": statement_account_id },
			paired_host,
		)
		.optional()
}

/// Stores `host` for `wallet`, in place of the host on its statement account.
pub fn save(conn: &Connection, wallet: &[u8; 32], host: &PairedHost) -> rusqlite::Result<()> {
	conn.prepare_cached(SAVE)?.execute(named_params! {
		":wallet": wallet,
		":statement_account_id": host.peer.statement_account_id,
		":encryption_public_key": host.peer.encryption_public_key,
		":host_name": host.metadata.host_name,
		":host_version": host.metadata.host_version,
		":platform_type": host.metadata.platform_type,
		":platform_version": host.metadata.platform_version,
		":stack": host.metadata.stack,
		":paired_at": host.paired_at,
	})?;
	Ok(())
}

/// Removes `peer` from the hosts of `wallet`, and returns whether it was
/// paired.
pub fn remove(
	conn: &Connection,
	wallet: &[u8; 32],
	peer: &PairedSsoPeer,
) -> rusqlite::Result<bool> {
	let removed = conn.prepare_cached(REMOVE)?.execute(named_params! {
		":wallet": wallet,
		":statement_account_id": peer.statement_account_id,
		":encryption_public_key": peer.encryption_public_key,
	})?;
	Ok(removed > 0)
}

fn paired_host(row: &Row<'_>) -> rusqlite::Result<PairedHost> {
	Ok(PairedHost {
		peer: PairedSsoPeer {
			statement_account_id: row.get("statement_account_id")?,
			encryption_public_key: row.get("encryption_public_key")?,
		},
		metadata: PairingProposalMetadata {
			host_name: row.get("host_name")?,
			host_version: row.get("host_version")?,
			platform_type: row.get("platform_type")?,
			platform_version: row.get("platform_version")?,
			stack: row.get("stack")?,
		},
		paired_at: row.get("paired_at")?,
	})
}
