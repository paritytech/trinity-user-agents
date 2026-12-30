//! [`RecoveredAssetsStore`]: records what a scan finds.

use std::sync::Arc;

use super::{ReconstructionDeps, asset_lookup::UsedIndex, index_keys::IndexKeys};
use crate::{
	coinage::{
		PurseId,
		ledger::{FoundAssets, create_recovered_purse, record_found_assets},
	},
	gap_scan::{FoundKey, ScannedPursesStore},
	installation::InstallationId,
	store::DbError,
};

/// Records found assets with the values that were read, and creates their purse.
pub struct RecoveredAssetsStore {
	deps: Arc<ReconstructionDeps>,
	ring_page_size: u32,
}

impl RecoveredAssetsStore {
	/// Records into the store of `deps`.
	pub fn new(deps: Arc<ReconstructionDeps>, ring_page_size: u32) -> Self {
		Self { deps, ring_page_size }
	}
}

#[async_trait::async_trait]
impl ScannedPursesStore<PurseId, IndexKeys, UsedIndex> for RecoveredAssetsStore {
	async fn record_recovered_keys(
		&self,
		purse: &PurseId,
		_installation: InstallationId,
		found: &[FoundKey<IndexKeys, UsedIndex>],
	) -> Result<(), DbError> {
		let usable: Vec<FoundAssets> =
			found.iter().filter_map(|index| index.holding.to_found_assets()).collect();
		if usable.is_empty() {
			return Ok(());
		}
		let (purse, now, page_size) = (*purse, (self.deps.clock)(), self.ring_page_size);
		let record = self.deps.store.write(move |tx| {
			create_recovered_purse(tx, purse, now)?;
			usable
				.iter()
				.try_for_each(|found| record_found_assets(tx, found, now, page_size))
		});
		record.await
	}
}
