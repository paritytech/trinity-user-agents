//! The ledger: what only this layer knows about its purses and assets.
//!
//! It stores no asset status. Whether an asset is in use or spent comes from
//! the durability layer's records and the rows of [`registration`], and it is
//! computed from a [`Snapshot`] each time it is read. Every write takes the
//! caller's store transaction, so it commits with whatever else the caller
//! writes.
//!
//! [`registration`]: super::registration

mod allocation;
mod assets;
mod chain_reads;
mod disclosure_marks;
mod installations;
mod observations;
mod peer_secrets;
mod purses;
mod scan_progress;
mod settings;
mod snapshot;
mod stored_policy;

pub use allocation::allocate;
pub use assets::{
	Asset, AssetKind, AssetRecord, FoundAssets, change_exponent, record_found_assets,
	set_missing_exponent, total_value,
};
pub use chain_reads::{
	AssetRead, BlockReads, CoinOnChain, CoinRead, EntryOnChain, EntryRead, ReadFailed,
};
pub use disclosure_marks::{
	Disclosure, MarkError, commit_marks, delete_uncommitted_marks, mark_disclosed, read_disclosure,
	record_final_claims, uncommitted_assets,
};
pub use installations::{KnownInstallation, add_installations};
pub use observations::{
	EntryObservation, FirstSeen, Observation, Observed, RecordedReads, highest_finalized_block,
	record_observations,
};
pub use peer_secrets::{
	delete_peer_secrets, read_peer_secret, store_peer_secrets, stored_peer_claims,
};
pub use purses::{
	PurseDeletionError, PurseOrigin, PurseRecord, PurseState, begin_delete, close_purse,
	create_purse, create_recovered_purse,
};
pub use scan_progress::{finish_scans, read_scan_progress, save_scan_position};
pub use snapshot::{Snapshot, snapshot};
pub use stored_policy::set_policy;

use rusqlite::Transaction;

use self::settings::{read_setting, write_setting};
use crate::store::DbError;

/// The setting that holds the number of the last id given to one of the
/// layer's own operations.
const OWN_OPERATIONS: &str = "own_operations";

/// The next id for one of the layer's own operations. No id is given out twice.
pub fn next_operation_id(tx: &Transaction<'_>) -> Result<[u8; 32], DbError> {
	let counter = read_setting(tx, OWN_OPERATIONS)?.map_or(0, |last: u64| last + 1);
	write_setting(tx, OWN_OPERATIONS, &counter)?;
	let mut id = [0u8; 32];
	id[..8].copy_from_slice(&counter.to_le_bytes());
	Ok(id)
}

#[cfg(test)]
mod tests;
