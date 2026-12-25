//! [`RecoveredAssets`]: records in B2 what a scan finds and how far it came.

use super::{asset_lookup::FoundAssets, index_keys::IndexKeys};
use crate::{
	coinage::{
		PurseId,
		ledger::{
			AssetRecord, BlockRef, ReadOutcome, read_scan_position, record_found_assets,
			save_scan_position,
		},
	},
	gap_scan::{FoundKey, ScanPosition, ScannedPursesStore},
	installation::InstallationId,
	store::{Db, DbError},
};

/// Records found assets with the values read at one block, and the position of each
/// scan.
pub struct RecoveredAssets {
	store: Db,
	block: BlockRef,
	now: u64,
	ring_page_size: u32,
}

impl RecoveredAssets {
	/// Records into `store` what a scan reads at `block`, which it chose at `now`.
	pub fn new(store: Db, block: BlockRef, now: u64, ring_page_size: u32) -> Self {
		Self { store, block, now, ring_page_size }
	}
}

#[async_trait::async_trait]
impl ScannedPursesStore<PurseId, IndexKeys, FoundAssets> for RecoveredAssets {
	async fn record_recovered_keys(
		&self,
		_purse: &PurseId,
		_installation: InstallationId,
		found: &[FoundKey<IndexKeys, FoundAssets>],
	) -> Result<(), DbError> {
		let found: Vec<(AssetRecord, ReadOutcome)> =
			found.iter().flat_map(|index| index.holding.0.iter().cloned()).collect();
		if found.is_empty() {
			return Ok(());
		}
		let Self { block, now, ring_page_size, .. } = *self;
		self.store
			.write(move |tx| record_found_assets(tx, block, &found, now, ring_page_size))
			.await
	}

	fn saves_positions(&self) -> bool {
		true
	}

	async fn saved_position(
		&self,
		purse: &PurseId,
		installation: InstallationId,
	) -> Result<Option<ScanPosition>, DbError> {
		let purse = *purse;
		self.store.read(move |conn| read_scan_position(conn, installation, purse)).await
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
