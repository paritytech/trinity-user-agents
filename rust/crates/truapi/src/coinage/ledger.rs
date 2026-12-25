//! B2 · The ledger: what only this layer knows about its purses and assets.
//!
//! It stores no asset status (invariant 1): whether an asset is in use or
//! spent comes from the durability layer's records and C1's rows, and B1
//! computes it from a [`Snapshot`]. Every write takes the caller's store
//! transaction, so it commits with whatever else the caller writes.

mod allocation;
mod assets;
mod disclosure_marks;
mod first_start;
mod installations;
mod observations;
mod peer_secrets;
mod purses;
mod settings;
mod snapshot;
mod stored_policy;

pub use allocation::allocate;
pub use assets::{
	Asset, AssetKind, AssetRecord, record_found_assets, set_import_output_exponent, total_value,
};
pub use disclosure_marks::{
	Mark, commit_marks, delete_uncommitted_marks, mark_disclosed, read_mark, record_final_claims,
	uncommitted_assets,
};
pub use first_start::{UndecodableBackup, has_started, initialize_on_first_start};
pub use installations::{
	ScanProgress, add_installations, mark_first_scan_done, read_scan_position, save_scan_position,
};
pub use observations::{
	BlockReads, BlockRef, CoinOnChain, CoinRead, EntryOnChain, EntryRead, FirstSeen, Observation,
	Observed, ReadOutcome, RingRevision, Subject, TokenId, UnloadAllowance, first_observed_at,
	highest_finalized, is_node_behind, record_observations,
};
pub use peer_secrets::{
	delete_peer_secrets, read_peer_secret, store_peer_secrets, stored_peer_claims,
};
pub use purses::{
	PurseDeletionError, PurseRecord, PurseState, begin_delete, close_purse, create_purse,
	purse_backup,
};
pub use snapshot::{Snapshot, snapshot};
pub use stored_policy::set_policy;

use rusqlite::Transaction;

use self::settings::{read_setting, write_setting};
use crate::store::DbError;

/// The setting that holds the number of the last id given to one of the
/// layer's own operations.
const OWN_OPERATIONS: &str = "own_operations";

/// The next id for one of the layer's own operations (F2 invariant 3).
pub fn next_operation_id(tx: &Transaction<'_>) -> Result<[u8; 32], DbError> {
	let counter = read_setting(tx, OWN_OPERATIONS)?.map_or(0, |last: u64| last + 1);
	write_setting(tx, OWN_OPERATIONS, &counter)?;
	let mut id = [0u8; 32];
	id[..8].copy_from_slice(&counter.to_le_bytes());
	Ok(id)
}

#[cfg(test)]
mod tests;
