//! Backup recovery finds NFTs that the user's other installations received. It
//! runs after a reinstall or a device transfer, and records the key of each NFT
//! and what the key holds.
//!
//! [`NftRecovery::start`] runs one task for the life of the runtime. While a
//! user is signed in and this installation is the active one, the task reads
//! which installations the user's seed registered. It scans each one it has not
//! finished yet, purse by purse, each batch of keys at the finalized block of
//! the time. After a failed run it waits and tries again, longer each time.
//!
//! While another installation is the active one, it can receive NFTs that this
//! one does not see. Every installation then needs a new scan. Purse calls wait
//! for recovery through [`NftRecovery::observe_finished`].

mod asset_hub;
mod recovered_purses;

use std::{collections::HashSet, ops::ControlFlow, sync::Arc, time::Duration};

use futures::{
	StreamExt,
	future::{self, Either},
	stream::{self, BoxStream},
};
use subxt::utils::H256;
use truapi::latest::GenericError;

use self::recovered_purses::{NftScannedPurses, recovery_passes};
pub use self::{asset_hub::AssetHubRecoveryChain, recovered_purses::recovery_scan_config};
use super::{HeldItem, ItemKey, ItemKeyDeriver, dao};
use crate::{
	BackgroundTask, Spawner,
	chain_runtime::RuntimeFailure,
	gap_scan::{GapScanConfig, HoldingLookup, PurseScanError, PurseScanner},
	host_logic::session::SessionState,
	installation::{InstallationId, InstallationProvider, InstallationStatus},
	installation_registry::RegistryReadError,
	store::{Db, DbError},
	stream_extensions::StreamExtensions,
	time::{Backoff, retry},
};

/// The pauses between failed runs while a session lasts.
const RETRY_PAUSES: Backoff = Backoff::new(Duration::from_secs(30), Duration::from_mins(30));

/// The pauses between failed attempts to save that a new scan is needed.
const SAVE_PAUSES: Backoff = Backoff::new(Duration::from_secs(1), Duration::from_mins(1));

/// Why a backup recovery run stopped before it finished.
#[derive(Debug, thiserror::Error)]
pub enum NftRecoveryError {
	/// The finalized block or a contract read could not be reached.
	#[error(transparent)]
	Chain(#[from] RuntimeFailure),
	/// The installation registry could not be read.
	#[error(transparent)]
	Registry(#[from] RegistryReadError),
	/// The current installation is not known yet.
	#[error("the current installation is unknown: {0}")]
	Installation(GenericError),
	/// The purse scan failed.
	#[error(transparent)]
	Scan(#[from] PurseScanError),
	/// The core database failed.
	#[error(transparent)]
	Db(#[from] DbError),
}

/// The chain reads a recovery run makes, each at a finalized block.
#[async_trait::async_trait]
pub trait RecoveryChain: Send + Sync {
	/// The latest finalized block.
	async fn finalized_block(&self) -> Result<H256, NftRecoveryError>;

	/// Every installation the session's seed registered, as of `at`.
	async fn registered_installations(
		&self,
		at: H256,
	) -> Result<HashSet<InstallationId>, NftRecoveryError>;

	/// What each of `keys` holds at `at`, in the same order, with `None` for
	/// a key that holds nothing.
	async fn holdings_at(
		&self,
		at: H256,
		keys: &[ItemKey],
	) -> anyhow::Result<Vec<Option<HeldItem>>>;
}

/// What item keys hold, each batch read through a [`RecoveryChain`] at the
/// latest finalized block, which the chain's follow still pins.
struct FinalizedHoldings {
	chain: Arc<dyn RecoveryChain>,
}

#[async_trait::async_trait]
impl HoldingLookup for FinalizedHoldings {
	type Key = ItemKey;
	type Holding = HeldItem;

	async fn read_holdings(&self, keys: &[ItemKey]) -> anyhow::Result<Vec<Option<HeldItem>>> {
		let at = self.chain.finalized_block().await?;
		self.chain.holdings_at(at, keys).await
	}
}

/// What backup recovery runs on.
pub struct NftRecoveryDeps {
	/// The core database the found keys go into.
	pub db: Db,
	/// The chain the installations and NFTs are read from.
	pub chain: Arc<dyn RecoveryChain>,
	/// Derives item keys from the session's seed.
	pub keys: Arc<dyn ItemKeyDeriver>,
	/// This app's installation, which is never scanned, and whether it is the
	/// active one.
	pub installation: Arc<dyn InstallationProvider>,
	/// The session the runs follow.
	pub session_state: Arc<SessionState>,
	/// Where the task runs.
	pub spawner: Spawner,
	/// How far each purse's keys are scanned, [`recovery_scan_config`] outside tests.
	pub scan_config: GapScanConfig,
}

/// Backup recovery, running for as long as this handle lives.
pub struct NftRecovery(RecoveryState);

/// Whether recovery runs on this host.
enum RecoveryState {
	/// The stack names no installation registry, so there is nothing to
	/// recover.
	Off,
	/// Recovery runs when the session and the installation status allow it. It
	/// keeps its progress in `db`.
	Running { db: Db, _following: BackgroundTask },
}

impl NftRecovery {
	/// Starts the recovery task on the spawner in `deps`.
	///
	/// If another installation is the active one, first saves that every
	/// installation needs a new scan. This installation can become the active
	/// one right after this returns, and must still run that scan.
	pub async fn start(deps: NftRecoveryDeps) -> Self {
		let db = deps.db.clone();
		if is_inactive(&deps.installation.current_status()) &&
			let Err(error) = require_new_scans(&db).await
		{
			warn_new_scans_not_saved(&error);
		}
		let spawner = deps.spawner.clone();
		let following = spawner.create_task(recover_while_active(deps));
		Self(RecoveryState::Running { db, _following: following })
	}

	/// Recovery on a host with nothing to recover, which is always finished.
	pub fn off() -> Self {
		Self(RecoveryState::Off)
	}

	/// Whether recovery has finished, now and after each change. It has
	/// finished once it scanned every installation in the registry.
	///
	/// `true` can change back to `false`. This happens when the user registers
	/// another installation, and when every installation needs a new scan.
	///
	/// A new purse must not be created before recovery has finished. Recovery
	/// recreates each old purse at its old id. A new purse with that id would
	/// get the old purse's NFTs.
	pub fn observe_finished(&self) -> BoxStream<'static, bool> {
		match &self.0 {
			RecoveryState::Off => stream::once(future::ready(true)).boxed(),
			RecoveryState::Running { db, .. } => {
				dao::observe_recovery_finished(db).map(reads_as_finished).boxed()
			},
		}
	}
}

/// Whether `reading` says recovery has finished. Logs a failed reading and
/// treats it as not finished.
fn reads_as_finished(reading: Result<bool, DbError>) -> bool {
	reading.unwrap_or_else(|error| {
		tracing::warn!(%error, "NFT backup recovery state unreadable");
		false
	})
}

/// Whether another installation is the active one.
fn is_inactive(status: &InstallationStatus) -> bool {
	matches!(status, InstallationStatus::Inactive { .. })
}

/// Saves that every installation needs a new scan. This includes the current
/// one, which the next run marks as finished without scanning it.
async fn require_new_scans(db: &Db) -> Result<(), DbError> {
	db.write(dao::mark_all_recoveries_pending).await
}

fn warn_new_scans_not_saved(error: &DbError) {
	tracing::warn!(%error, "the need for a new NFT scan is not saved yet, retrying");
}

/// Runs recovery while a user is signed in and this installation is the
/// active one.
///
/// Every change stops the current run first. A stopped run cannot mark an
/// installation as finished after it needs a new scan, and cannot derive keys
/// from the next user's seed.
async fn recover_while_active(deps: NftRecoveryDeps) {
	let mut changes = status_after_each_change(&deps);
	let mut next_status = changes.next().await;
	while let Some(status) = next_status {
		if is_inactive(&status) {
			require_new_scans_until_saved(&deps.db).await;
		}
		next_status = recover_until_change(&deps, &status, &mut changes).await;
	}
}

/// The installation status now, and again each time the status or the session
/// changes.
fn status_after_each_change(deps: &NftRecoveryDeps) -> BoxStream<'static, InstallationStatus> {
	let sessions = deps.session_state.subscribe();
	let statuses = deps.installation.active_installation_status();
	statuses.combine_latest(sessions).map(|(status, _)| status).boxed()
}

/// Runs recovery if a user is signed in and `status` is active. Returns the
/// next status from `changes` as soon as it arrives, which stops the run.
async fn recover_until_change(
	deps: &NftRecoveryDeps,
	status: &InstallationStatus,
	changes: &mut BoxStream<'static, InstallationStatus>,
) -> Option<InstallationStatus> {
	if *status != InstallationStatus::Active || deps.session_state.current().is_none() {
		return changes.next().await;
	}
	let run = core::pin::pin!(recover_until_done(deps));
	match future::select(changes.next(), run).await {
		Either::Left((next_status, _)) => next_status,
		Either::Right(((), next_status)) => next_status.await,
	}
}

/// Saves that every installation needs a new scan. Tries again until the
/// write succeeds.
async fn require_new_scans_until_saved(db: &Db) {
	let mut pauses = SAVE_PAUSES;
	retry(
		|| async {
			let saved = require_new_scans(db).await;
			saved.map_or_else(ControlFlow::Continue, ControlFlow::Break)
		},
		|error| {
			warn_new_scans_not_saved(&error);
			pauses.next_pause()
		},
	)
	.await;
}

/// Runs recovery until a run succeeds, pausing longer after each failure.
async fn recover_until_done(deps: &NftRecoveryDeps) {
	let mut pauses = RETRY_PAUSES;
	retry(
		|| async {
			let outcome = run_recovery_once(deps).await;
			outcome.map_or_else(ControlFlow::Continue, ControlFlow::Break)
		},
		|error| {
			tracing::warn!(%error, "NFT backup recovery failed, retrying");
			pauses.next_pause()
		},
	)
	.await;
}

/// One run: reads the registered installations at the finalized block and
/// scans every installation not finished yet.
async fn run_recovery_once(deps: &NftRecoveryDeps) -> Result<(), NftRecoveryError> {
	let current = deps
		.installation
		.current_installation()
		.await
		.map_err(NftRecoveryError::Installation)?;
	let at = deps.chain.finalized_block().await?;
	let registered = deps.chain.registered_installations(at).await?;
	record_registered_installations(&deps.db, current, registered).await?;
	let pending = deps.db.read(dao::pending_recoveries).await?;
	recover_installations(deps, pending).await
}

/// Records `current` as finished, so it is never scanned, and each other
/// installation in `registered` as pending unless already recorded. After
/// the first read on this install, recovery is finished exactly when no
/// recorded installation is pending.
async fn record_registered_installations(
	db: &Db,
	current: InstallationId,
	registered: HashSet<InstallationId>,
) -> Result<(), DbError> {
	db.write(move |tx| {
		dao::mark_recovery_done(tx, current)?;
		registered
			.iter()
			.try_for_each(|installation| dao::insert_pending_recovery(tx, *installation))
	})
	.await
}

/// Scans every purse of [`recovery_passes`] under all of `installations`,
/// then marks the installations as finished.
///
/// All installations number their purses in one shared sequence. A purse
/// therefore counts as empty only when it is empty under every installation.
async fn recover_installations(
	deps: &NftRecoveryDeps,
	installations: Vec<InstallationId>,
) -> Result<(), NftRecoveryError> {
	if installations.is_empty() {
		return Ok(());
	}
	tracing::info!(installations = installations.len(), "NFT backup recovery scanning");
	let holdings = Arc::new(FinalizedHoldings { chain: deps.chain.clone() });
	let store = NftScannedPurses::new(deps.db.clone());
	let scanner = PurseScanner::new(
		deps.keys.clone(),
		holdings,
		installations.clone(),
		store,
		deps.scan_config,
	);
	let recorded = deps.db.read(dao::purse_ids).await?;
	scanner.scan_purse_passes(&recovery_passes(recorded)).await?;
	mark_installations_done(&deps.db, installations).await?;
	tracing::info!("NFT backup recovery finished");
	Ok(())
}

/// Records each of `installations` as finished.
async fn mark_installations_done(
	db: &Db,
	installations: Vec<InstallationId>,
) -> Result<(), DbError> {
	db.write(move |tx| {
		installations
			.iter()
			.try_for_each(|installation| dao::mark_recovery_done(tx, *installation))
	})
	.await
}

#[cfg(test)]
mod tests;
