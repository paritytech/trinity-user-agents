//! Recovery: finds the coins and entries that other installations of the seed left on chain.
//!
//! A reinstalled app has an empty store, but its seed still controls what the earlier
//! installation holds. [`Reconstructor`] finds it in two steps. The registry lists the ids of all
//! installations of the seed. A scan then derives the keys of each of them in order, reads them at
//! a finalized block, and records what they hold.
//!
//! There are two scans, and only one runs at a time:
//!
//! * The first scan of an installation runs by itself. It covers all its purses, also those that
//!   the store does not know.
//! * The deep search is started by the user. It reads further, and covers the purses that the store
//!   knows.
//!
//! A scan that stops, for example because the app is closed, goes on later where it stopped. Once
//! it has finished, the next one starts at the first key again.
//!
//! A scan finds assets, not operations. How long an entry was in its ring before is lost, so its
//! waiting time starts when it is found.

mod asset_lookup;
mod index_keys;
mod recovered_assets;
mod saved_scan_progress;
mod scan_block;

use core::{iter, num::NonZeroU32, time::Duration};
use std::sync::Arc;

use futures::lock::Mutex;

use self::{
	asset_lookup::AssetLookup, recovered_assets::RecoveredAssetsStore,
	saved_scan_progress::SavedScanProgress, scan_block::check_block_is_recent,
};
use super::{
	ChainParams, PurseId, Snapshot,
	assembly::{AssetKeys, KeysUnavailable, Seed},
	chain::CoinageChainReader,
	ledger::{self, add_installations, finish_scans},
};
use crate::{
	chain::StorageWatchError,
	gap_scan::{
		GapScanConfig, IndexScan, ListedPurseIds, PurseScanError, PurseScanPass, PurseScanner,
		SequentialPurseIds,
	},
	installation::InstallationId,
	installation_registry::{RegisteredInstallations, RegistryReadError},
	platform::StackRun,
	store::{Db, DbError},
};

/// How far the scans read.
#[derive(Clone, Copy)]
pub struct ScanConfig {
	/// How the first scan of an installation reads each of its purses.
	pub first_scan: IndexScan,
	/// How the deep search reads each purse.
	pub deep_search: IndexScan,
	/// How many empty purses in a row end the search for unknown purses.
	pub purse_gap: NonZeroU32,
}

impl ScanConfig {
	/// The scans the core runs. The numbers of keys are those of both apps.
	pub const SHIPPED: Self = {
		let batch_size = NonZeroU32::new(500).expect("500 is not zero");
		let ten = NonZeroU32::new(10).expect("10 is not zero");
		Self {
			first_scan: IndexScan::UntilGap(GapScanConfig { gap_size: 2000, batch_size }),
			deep_search: IndexScan::PastFinishedScans { batches: ten, batch_size },
			purse_gap: ten,
		}
	};
}

/// What recovery reads and writes.
pub struct ReconstructionDeps {
	/// The shared store.
	pub store: Db,
	/// The recovery phrase's entropy, which derives the keys that are read.
	pub seed: Arc<dyn Seed>,
	/// The current time, in Unix seconds.
	pub clock: Arc<dyn Fn() -> u64 + Send + Sync>,
	/// The People chain, which runs the coinage pallet.
	pub chain: CoinageChainReader,
	/// The run of the stack that the People chain belongs to.
	pub stack_run: StackRun,
	/// The installations that the seed registered. None when the stack names no
	/// contract that lists them.
	pub registered: Option<Arc<RegisteredInstallations>>,
	/// How far the scans read, [`ScanConfig::SHIPPED`] outside tests.
	pub scan_config: ScanConfig,
}

/// Why recovery stopped. After each of these the caller tries again later.
#[must_use]
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
pub enum ReconstructError {
	/// The keys of the seed cannot be derived now.
	Keys(KeysUnavailable),
	/// The registry could not be read.
	#[display("the installations of the seed could not be read: {_0}")]
	Registry(RegistryReadError),
	/// The finalized block of the People chain, or its time, could not be read.
	#[display("the finalized block could not be read: {_0}")]
	FinalizedBlock(StorageWatchError),
	/// The node still syncs, because a higher block was finalized already. It shows
	/// newer coins as absent.
	#[display("the node still syncs, a block above its finalized block {finalized} was seen")]
	#[from(skip)]
	NodeBehind {
		/// The number of the node's finalized block.
		finalized: u64,
	},
	/// The node still syncs, because its finalized block is old by the clock.
	#[display("the finalized block is {age:?} old, expected at most {limit:?}")]
	#[from(skip)]
	BlockTooOld {
		/// The age of the block.
		age: Duration,
		/// The age that it may have.
		limit: Duration,
	},
	/// A purse could not be scanned.
	Scan(PurseScanError),
	/// The store failed.
	Store(DbError),
}

/// Which keys a scan reads.
#[derive(Clone, Copy, Debug)]
enum ScanKind {
	/// All purses, each until a gap.
	First,
	/// The purses that the store knows, each further than any scan before.
	Deep,
}

/// Recovers what the other installations of the seed hold.
pub struct Reconstructor {
	deps: Arc<ReconstructionDeps>,
	/// Held for a whole scan. Two scans would replace each other's saved positions.
	running_scan: Mutex<()>,
}

impl Reconstructor {
	/// A reconstructor over `deps`. The layer keeps one, so that only one scan runs.
	pub fn new(deps: ReconstructionDeps) -> Self {
		Self { deps: Arc::new(deps), running_scan: Mutex::default() }
	}

	/// Reads which installations the seed registered, and adds the unknown ones to the store.
	///
	/// The layer calls it at each start, until it succeeds once. Without a contract that lists
	/// installations there is nothing to add.
	pub async fn add_registered_installations(&self) -> Result<(), ReconstructError> {
		let Some(registered) = &self.deps.registered else { return Ok(()) };
		let block = registered.read_finalized_block().await?;
		check_block_is_recent(block.time, (self.deps.clock)())?;
		let listed = registered.read_installations(block.hash).await?;
		let listed: Vec<InstallationId> = listed.into_iter().collect();
		self.deps.store.write(move |tx| add_installations(tx, &listed)).await?;
		Ok(())
	}

	/// Gives every known installation its first scan, unless it had one. Waits while
	/// another scan runs.
	pub async fn run_first_scans(&self, params: &ChainParams) -> Result<(), ReconstructError> {
		let _running = self.running_scan.lock().await;
		self.scan_unscanned_installations(params).await
	}

	/// Runs the deep search of every known installation, those registered since the last
	/// read of the registry included. Waits while another scan runs.
	///
	/// An installation gets its first scan before that, because only the first scan finds unknown
	/// purses. When the registry cannot be read, the installations that the store knows are
	/// still searched. Fails when the registry cannot be read and the store knows no
	/// installation, because nothing was searched then.
	pub async fn run_deep_search(&self, params: &ChainParams) -> Result<(), ReconstructError> {
		let _running = self.running_scan.lock().await;
		let registry_read = self.add_registered_installations().await;
		self.scan_unscanned_installations(params).await?;
		let view = self.deps.store.read(ledger::snapshot).await?;
		// One that was added during the first scans is left out. A finished search would count
		// as its first scan.
		let known = view.known_installations().iter().filter(|known| known.first_scan_done);
		let installations: Vec<InstallationId> = known.map(|known| known.id).collect();
		if installations.is_empty() {
			return registry_read;
		}
		if let Err(error) = registry_read {
			tracing::warn!(%error, "the deep search covers only the installations already known");
		}
		self.scan(ScanKind::Deep, installations, &view, params).await
	}

	async fn scan_unscanned_installations(
		&self,
		params: &ChainParams,
	) -> Result<(), ReconstructError> {
		let view = self.deps.store.read(ledger::snapshot).await?;
		let unscanned = view.unscanned_installations();
		if unscanned.is_empty() {
			return Ok(());
		}
		self.scan(ScanKind::First, unscanned, &view, params).await
	}

	/// Runs one scan of `installations` to its end and records that it has finished.
	///
	/// All installations number their purses in one shared sequence. So a purse counts as empty
	/// only when it is empty under every one of them. A failure stops the scan of all, and the
	/// next one goes on from the saved positions.
	async fn scan(
		&self,
		kind: ScanKind,
		installations: Vec<InstallationId>,
		view: &Snapshot,
		params: &ChainParams,
	) -> Result<(), ReconstructError> {
		// Fails early while the node still syncs, before any key is derived. Every batch reads the
		// finalized block again.
		self.deps.read_synced_finalized_block().await?;
		tracing::info!(?kind, installations = installations.len(), "coinage recovery scans");
		let scanner = self.build_scanner(kind, installations.clone(), params).await?;
		scanner.scan_purse_passes(&self.scan_passes(kind, view)).await?;
		self.deps.store.write(move |tx| finish_scans(tx, &installations)).await?;
		tracing::info!(?kind, "coinage recovery finished a scan");
		Ok(())
	}

	async fn build_scanner(
		&self,
		kind: ScanKind,
		installations: Vec<InstallationId>,
		params: &ChainParams,
	) -> Result<PurseScanner<AssetKeys, AssetLookup, RecoveredAssetsStore>, ReconstructError> {
		let keys = AssetKeys::load(&*self.deps.seed).await?;
		let lookup = AssetLookup::new(self.deps.clone(), keys.clone(), params.clone());
		let assets = RecoveredAssetsStore::new(self.deps.clone(), params.config().ring_page_size);
		let scan = match kind {
			ScanKind::First => self.deps.scan_config.first_scan,
			ScanKind::Deep => self.deps.scan_config.deep_search,
		};
		let scanner =
			PurseScanner::new(Arc::new(keys), Arc::new(lookup), installations, assets, scan);
		Ok(scanner.with_saved_progress(Arc::new(SavedScanProgress::new(self.deps.store.clone()))))
	}

	/// The main purse and the other known ones. The first scan then counts up from purse 0 until
	/// a gap. It skips a purse that is known and starts to count empty purses again there.
	fn scan_passes(&self, kind: ScanKind, view: &Snapshot) -> Vec<PurseScanPass<PurseId>> {
		let product_purses = view.purses().map(|purse| purse.id);
		let main_first = iter::once(PurseId::MAIN).chain(product_purses).collect();
		let known = PurseScanPass {
			purse_ids: Arc::new(ListedPurseIds::new(main_first)),
			stop_after_gap: None,
		};
		let unknown = PurseScanPass {
			purse_ids: Arc::new(SequentialPurseIds::new(0..PurseId::MAIN.0)),
			stop_after_gap: Some(self.deps.scan_config.purse_gap),
		};
		match kind {
			ScanKind::First => vec![known, unknown],
			ScanKind::Deep => vec![known],
		}
	}
}

#[cfg(test)]
mod tests;
