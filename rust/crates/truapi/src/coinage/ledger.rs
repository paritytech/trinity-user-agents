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
pub use assets::{Asset, AssetKind, AssetRecord, adopt, fix_import_output};
pub use disclosure_marks::{
	Mark, commit_disclosed, mark, mark_disclosed, record_final_claims, release_disclosed,
	uncommitted_assets,
};
pub use first_start::{has_started, record_first_start};
pub use installations::{ScanProgress, add_installations, record_scan};
pub use observations::{
	BlockRef, CoinOnChain, CoinRead, EntryOnChain, EntryRead, Facts, FirstSeen, Observation,
	Observed, Read, Subject, TokenId, UnloadAllowance, observe,
};
pub use peer_secrets::{forget_secrets, keep_secrets, secret};
pub use purses::{
	LedgerError, PurseRecord, PurseState, begin_delete, close_purse, create_purse, purse_backup,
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
