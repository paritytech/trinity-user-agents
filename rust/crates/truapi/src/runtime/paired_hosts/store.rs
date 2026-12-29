//! The paired hosts in the core database, one row for each wallet and peer.

use rusqlite::{Connection, OptionalExtension, Row, named_params};

use super::PairedHost;
use crate::platform::{PairedSsoPeer, PairingProposalMetadata};

const LIST: &str = r"
	SELECT statement_account_id, encryption_public_key, host_name, host_version,
		platform_type, platform_version, stack, paired_at
	FROM paired_host
	WHERE wallet = :wallet
	ORDER BY paired_at, statement_account_id";

const PAIRED_AT: &str = r"
	SELECT paired_at
	FROM paired_host
	WHERE wallet = :wallet AND statement_account_id = :statement_account_id";

const SAVE: &str = r"
	INSERT INTO paired_host (wallet, statement_account_id, encryption_public_key, host_name,
		host_version, platform_type, platform_version, stack, paired_at)
	VALUES (:wallet, :statement_account_id, :encryption_public_key, :host_name,
		:host_version, :platform_type, :platform_version, :stack, :paired_at)
	ON CONFLICT (wallet, statement_account_id) DO UPDATE SET
		encryption_public_key = excluded.encryption_public_key,
		host_name = excluded.host_name,
		host_version = excluded.host_version,
		platform_type = excluded.platform_type,
		platform_version = excluded.platform_version,
		stack = excluded.stack";

const REMOVE: &str = r"
	DELETE FROM paired_host
	WHERE wallet = :wallet AND statement_account_id = :statement_account_id";

/// The hosts paired with `wallet`, oldest first.
pub fn list(conn: &Connection, wallet: &[u8; 32]) -> rusqlite::Result<Vec<PairedHost>> {
	conn.prepare_cached(LIST)?
		.query_map(named_params! { ":wallet": wallet }, paired_host)?
		.collect()
}

/// When the host with `statement_account_id` paired with `wallet`, or `None`
/// when it is not paired.
pub fn paired_at(
	conn: &Connection,
	wallet: &[u8; 32],
	statement_account_id: &[u8; 32],
) -> rusqlite::Result<Option<u64>> {
	conn.prepare_cached(PAIRED_AT)?
		.query_row(
			named_params! { ":wallet": wallet, ":statement_account_id": statement_account_id },
			|row| row.get("paired_at"),
		)
		.optional()
}

/// Stores `host` for `wallet`. A host that is already paired keeps the time
/// it first paired at and takes the rest of `host`.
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

/// Removes the host with `statement_account_id` from `wallet`, and returns
/// whether it was paired.
pub fn remove(
	conn: &Connection,
	wallet: &[u8; 32],
	statement_account_id: &[u8; 32],
) -> rusqlite::Result<bool> {
	let removed = conn.prepare_cached(REMOVE)?.execute(
		named_params! { ":wallet": wallet, ":statement_account_id": statement_account_id },
	)?;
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
