//! [`SavedScanProgress`]: how far the scans have come, kept in the ledger.

use crate::{
	coinage::{
		PurseId,
		ledger::{read_scan_progress, save_scan_position},
	},
	gap_scan::{IndexSpaceProgress, ScanPosition, ScanProgressStore},
	installation::InstallationId,
	store::{Db, DbError},
};

/// The progress of the scans, so that one that was interrupted goes on where it stopped.
pub struct SavedScanProgress(Db);

impl SavedScanProgress {
	/// Keeps the progress in `store`.
	pub fn new(store: Db) -> Self {
		Self(store)
	}
}

#[async_trait::async_trait]
impl ScanProgressStore<PurseId> for SavedScanProgress {
	async fn read_progress(
		&self,
		purse: &PurseId,
		installation: InstallationId,
	) -> Result<IndexSpaceProgress, DbError> {
		let purse = *purse;
		self.0.read(move |conn| read_scan_progress(conn, installation, purse)).await
	}

	async fn save_position(
		&self,
		purse: &PurseId,
		installation: InstallationId,
		position: ScanPosition,
	) -> Result<(), DbError> {
		let purse = *purse;
		self.0
			.write(move |tx| save_scan_position(tx, installation, purse, position))
			.await
	}
}
