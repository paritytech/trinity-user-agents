//! The layer's first start on a store, which happens once (G3 invariant 3).

use parity_scale_codec::Decode;
use rusqlite::{Connection, Transaction};

use super::{
	purses::{PurseRecord, PurseState, read_purse, write_purse},
	settings::{read_setting, write_setting},
	stored_policy::set_policy,
};
use crate::{coinage::PrivacyPolicy, store::DbError};

/// The setting that marks the layer as started. It holds the time of the first
/// start, in Unix seconds.
const STARTED_AT: &str = "started_at";

/// The purse backup does not decode.
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[display("the purse backup does not decode")]
pub struct UndecodableBackup;

/// Stores the initial policy, restores the purse backup if one is given,
/// records the main purse, which exists as soon as the seed does (G3
/// invariant 2), and marks the layer as started at `now`.
///
/// Does nothing on a store where the layer has started before. The mark
/// decides that, not the installation id: the core stores the id before the
/// layer starts, so the id says nothing about whether the backup was restored.
pub fn initialize_on_first_start(
	tx: &Transaction<'_>,
	policy: &PrivacyPolicy,
	backup: Option<&[u8]>,
	now: u64,
) -> Result<Result<(), UndecodableBackup>, DbError> {
	if has_started(tx)? {
		return Ok(Ok(()));
	}
	let Ok(restored) = decode_backup(backup) else {
		return Ok(Err(UndecodableBackup));
	};
	set_policy(tx, policy)?;
	write_setting(tx, STARTED_AT, &now)?;
	for purse in restored.into_iter().map(reopen_deleting).chain([PurseRecord::main(now)]) {
		if read_purse(tx, purse.id)?.is_none() {
			write_purse(tx, &purse)?;
		}
	}
	Ok(Ok(()))
}

/// Whether the layer has started on this store.
pub fn has_started(conn: &Connection) -> Result<bool, DbError> {
	Ok(started_at(conn)?.is_some())
}

/// When the layer first started on this store, in Unix seconds.
pub fn started_at(conn: &Connection) -> Result<Option<u64>, DbError> {
	read_setting(conn, STARTED_AT)
}

/// `purse` as a restored backup brings it back. A deletion that was open when
/// the backup was made has no operation in the new store, so nothing would ever
/// finish it. The purse is open again, and its owner can delete it again.
fn reopen_deleting(purse: PurseRecord) -> PurseRecord {
	match purse.state {
		PurseState::Deleting { .. } => PurseRecord { state: PurseState::Open, ..purse },
		PurseState::Open | PurseState::Closed { .. } => purse,
	}
}

fn decode_backup(backup: Option<&[u8]>) -> Result<Vec<PurseRecord>, parity_scale_codec::Error> {
	backup.map_or(Ok(Vec::new()), |mut bytes| Vec::decode(&mut bytes))
}
