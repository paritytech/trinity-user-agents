//! The paired hosts in the core database, one row for each wallet and
//! statement account.

use const_format::concatcp;
use futures::stream::BoxStream;
use rusqlite::{Connection, OptionalExtension, Row, named_params};

use super::{DeviceSyncCheckpoint, PairedHost, PairingId};
use crate::{
	platform::{PairedSsoPeer, PairingProposalMetadata},
	store::{Db, DbError},
};

const HOST_COLUMNS: &str = r"
	SELECT pairing_id, statement_account_id, encryption_public_key, host_name, host_version,
		platform_type, platform_version, stack, paired_at";

const CHECKPOINT_COLUMNS: &str = "outgoing_update_time, last_sync_offer_id";

const LIST: &str = concatcp!(
	HOST_COLUMNS,
	r"
	FROM paired_host
	WHERE wallet = :wallet
	ORDER BY paired_at, statement_account_id"
);

const GET: &str = concatcp!(
	HOST_COLUMNS,
	", ",
	CHECKPOINT_COLUMNS,
	r"
	FROM paired_host
	WHERE wallet = :wallet AND statement_account_id = :statement_account_id"
);

const SAVE: &str = r"
	INSERT OR REPLACE INTO paired_host (pairing_id, wallet, statement_account_id, encryption_public_key,
		host_name, host_version, platform_type, platform_version, stack, paired_at,
		outgoing_update_time, last_sync_offer_id)
	VALUES (:pairing_id, :wallet, :statement_account_id, :encryption_public_key, :host_name,
		:host_version, :platform_type, :platform_version, :stack, :paired_at,
		:outgoing_update_time, :last_sync_offer_id)
	RETURNING pairing_id";

const FOR_PAIRING: &str = r"
	WHERE wallet = :wallet AND pairing_id = :pairing_id";

const REMOVE: &str = concatcp!("DELETE FROM paired_host", FOR_PAIRING);

const CHECKPOINT: &str = concatcp!(
	"SELECT ",
	CHECKPOINT_COLUMNS,
	r"
	FROM paired_host",
	FOR_PAIRING
);

const ADVANCE: &str = concatcp!(
	r"
	UPDATE paired_host
	SET outgoing_update_time = max(coalesce(outgoing_update_time, 0), :through_ms)",
	FOR_PAIRING
);

const SAVE_OFFER: &str = concatcp!(
	r"
	UPDATE paired_host
	SET last_sync_offer_id = :offer_id",
	FOR_PAIRING
);

/// A pairing to put back if a replacement's handshake fails.
pub struct StoredHost {
	/// The record visible to the host application.
	pub host: PairedHost,
	checkpoint: DeviceSyncCheckpoint,
}

impl StoredHost {
	/// Restore the pairing with its original id and progress.
	pub fn restore(self, conn: &Connection, wallet: &[u8; 32]) -> rusqlite::Result<()> {
		let PairedHost { pairing_id, peer, metadata, paired_at } = self.host;
		save(conn, wallet, peer, metadata, paired_at, Some((pairing_id, self.checkpoint)))?;
		Ok(())
	}
}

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
) -> rusqlite::Result<Option<StoredHost>> {
	conn.prepare_cached(GET)?
		.query_row(
			named_params! { ":wallet": wallet, ":statement_account_id": statement_account_id },
			|row| Ok(StoredHost { host: paired_host(row)?, checkpoint: checkpoint(row)? }),
		)
		.optional()
}

/// Start a fresh pairing in place of any host on this statement account.
pub fn insert(
	conn: &Connection,
	wallet: &[u8; 32],
	peer: PairedSsoPeer,
	metadata: PairingProposalMetadata,
	paired_at: u64,
) -> rusqlite::Result<PairedHost> {
	save(conn, wallet, peer, metadata, paired_at, None)
}

fn save(
	conn: &Connection,
	wallet: &[u8; 32],
	peer: PairedSsoPeer,
	metadata: PairingProposalMetadata,
	paired_at: u64,
	restored: Option<(PairingId, DeviceSyncCheckpoint)>,
) -> rusqlite::Result<PairedHost> {
	let (id, checkpoint) = restored.unzip();
	let checkpoint = checkpoint.unwrap_or_default();
	let pairing_id = conn.prepare_cached(SAVE)?.query_row(
		named_params! {
			":pairing_id": id.map(|id| id.0),
			":wallet": wallet,
			":statement_account_id": peer.statement_account_id,
			":encryption_public_key": peer.encryption_public_key,
			":host_name": metadata.host_name,
			":host_version": metadata.host_version,
			":platform_type": metadata.platform_type,
			":platform_version": metadata.platform_version,
			":stack": metadata.stack,
			":paired_at": paired_at,
			":outgoing_update_time": checkpoint.outgoing_update_time,
			":last_sync_offer_id": checkpoint.last_sync_offer_id,
		},
		|row| row.get("pairing_id").map(PairingId),
	)?;
	Ok(PairedHost { pairing_id, peer, metadata, paired_at })
}

/// Remove `id` only if it still belongs to `wallet`.
///
/// A disconnect from a retired session leaves its replacement intact.
pub fn remove(conn: &Connection, wallet: &[u8; 32], id: PairingId) -> rusqlite::Result<bool> {
	let removed = conn.prepare_cached(REMOVE)?.execute(named_params! {
		":wallet": wallet,
		":pairing_id": id.0,
	})?;
	Ok(removed > 0)
}

/// The progress for this pairing, if it still belongs to `wallet`.
pub fn device_sync_checkpoint(
	conn: &Connection,
	wallet: &[u8; 32],
	id: PairingId,
) -> rusqlite::Result<Option<DeviceSyncCheckpoint>> {
	conn.prepare_cached(CHECKPOINT)?
		.query_row(named_params! { ":wallet": wallet, ":pairing_id": id.0 }, checkpoint)
		.optional()
}

/// Record a completed scan without letting a late acknowledgement rewind it.
///
/// Returns whether the pairing still belongs to `wallet`.
pub fn advance_device_sync_checkpoint(
	conn: &Connection,
	wallet: &[u8; 32],
	id: PairingId,
	through_ms: u64,
) -> rusqlite::Result<bool> {
	let matched = conn.prepare_cached(ADVANCE)?.execute(named_params! {
		":wallet": wallet,
		":pairing_id": id.0,
		":through_ms": through_ms,
	})?;
	Ok(matched > 0)
}

/// Remember an offer independently of the outgoing scan.
///
/// Returns whether the pairing still belongs to `wallet`.
pub fn save_device_sync_offer(
	conn: &Connection,
	wallet: &[u8; 32],
	id: PairingId,
	offer_id: &str,
) -> rusqlite::Result<bool> {
	let matched = conn.prepare_cached(SAVE_OFFER)?.execute(named_params! {
		":wallet": wallet,
		":pairing_id": id.0,
		":offer_id": offer_id,
	})?;
	Ok(matched > 0)
}

fn checkpoint(row: &Row<'_>) -> rusqlite::Result<DeviceSyncCheckpoint> {
	Ok(DeviceSyncCheckpoint {
		outgoing_update_time: row.get("outgoing_update_time")?,
		last_sync_offer_id: row.get("last_sync_offer_id")?,
	})
}

fn paired_host(row: &Row<'_>) -> rusqlite::Result<PairedHost> {
	Ok(PairedHost {
		pairing_id: PairingId(row.get("pairing_id")?),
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

#[cfg(test)]
mod tests;
