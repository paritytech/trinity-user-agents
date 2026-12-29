//! [`RecoveredAssets`]: records what a scan finds, and how far it has come.

use std::sync::Arc;

use super::{ReconstructionDeps, index_keys::IndexKeys};
use crate::{
	coinage::{
		PurseId,
		ledger::{
			FoundAssets, create_recovered_purse, read_scan_progress, record_found_assets,
			save_scan_position,
		},
	},
	gap_scan::{FoundKey, IndexSpaceProgress, ScanPosition, ScanProgressStore, ScannedPursesStore},
	installation::InstallationId,
	store::DbError,
};

/// Records found assets with the values that were read, and creates their purse.
pub struct RecoveredAssets {
	deps: Arc<ReconstructionDeps>,
	ring_page_size: u32,
}

impl RecoveredAssets {
	/// Records into the store of `deps`.
	pub fn new(deps: Arc<ReconstructionDeps>, ring_page_size: u32) -> Self {
		Self { deps, ring_page_size }
	}
}

#[async_trait::async_trait]
impl ScannedPursesStore<PurseId, IndexKeys, FoundAssets> for RecoveredAssets {
	async fn record_recovered_keys(
		&self,
		purse: &PurseId,
		_installation: InstallationId,
		found: &[FoundKey<IndexKeys, FoundAssets>],
	) -> Result<(), DbError> {
		let usable: Vec<FoundAssets> = found
			.iter()
			.map(|index| index.holding.clone())
			.filter(|found| !found.is_empty())
			.collect();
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

#[async_trait::async_trait]
impl ScanProgressStore<PurseId> for ReconstructionDeps {
	async fn read_progress(
		&self,
		purse: &PurseId,
		installation: InstallationId,
	) -> Result<IndexSpaceProgress, DbError> {
		let purse = *purse;
		self.store.read(move |conn| read_scan_progress(conn, installation, purse)).await
	}

	async fn save_position(
		&self,
		purse: &PurseId,
		installation: InstallationId,
		position: ScanPosition,
	) -> Result<(), DbError> {
		let purse = *purse;
		self.store
			.write(move |tx| save_scan_position(tx, installation, purse, position))
			.await
	}
}
