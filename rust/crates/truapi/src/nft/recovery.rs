//! Backup recovery: finds the NFTs the seed's purses hold under its other
//! installations, after a reinstall or a device transfer, and records their
//! keys and what they hold.
//!
//! [`NftRecovery::start`] runs one task for the life of the runtime. While a
//! session is active and this installation is the user's active one, the task
//! reads the installations the seed registered and scans every one it has not
//! finished, purse by purse, at one finalized block. It retries a failed run
//! with a growing pause. Once another installation is the active one, every
//! installation needs a new scan, because the other one can receive NFTs that
//! this one never sees. [`NftRecovery::observe_finished`] is what purse calls
//! wait on.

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

/// The chain reads a recovery run makes, all at one finalized block.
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

/// What item keys hold at one block, read through a [`RecoveryChain`].
struct HoldingsAtBlock {
	chain: Arc<dyn RecoveryChain>,
	at: H256,
}

#[async_trait::async_trait]
impl HoldingLookup for HoldingsAtBlock {
	type Key = ItemKey;
	type Holding = HeldItem;

	async fn read_holdings(&self, keys: &[ItemKey]) -> anyhow::Result<Vec<Option<HeldItem>>> {
		self.chain.holdings_at(self.at, keys).await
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
	/// The installation this app runs as, which is never scanned, and whether
	/// it is the active one.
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
	/// Recovery follows the sessions and the installation status, and records
	/// its progress in `db`.
	Running { db: Db, _following: BackgroundTask },
}

impl NftRecovery {
	/// Starts on the deps' spawner. When another installation is the active one
	/// already, returns after saving that every installation needs a new scan,
	/// so the need survives this one becoming active right away.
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

	/// Whether recovery has read the installation registry and finished every
	/// installation it found there, now and after each change.
	///
	/// It becomes unfinished again when an installation is registered later, or
	/// when every installation needs a new scan. The next run finishes it. A
	/// purse created at an id an earlier purse is recreated at would take over
	/// that purse's NFTs, because an item's purse is also the purse its key is
	/// derived under.
	pub fn observe_finished(&self) -> BoxStream<'static, bool> {
		match &self.0 {
			RecoveryState::Off => stream::once(future::ready(true)).boxed(),
			RecoveryState::Running { db, .. } => {
				dao::observe_recovery_finished(db).map(reads_as_finished).boxed()
			},
		}
	}
}

/// Whether `reading` says recovery has finished. An unreadable state is
/// logged and is not finished.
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

/// Saves that every installation needs a new scan. A run marks the current
/// one as finished again when it starts.
async fn require_new_scans(db: &Db) -> Result<(), DbError> {
	db.write(dao::mark_all_recoveries_pending).await
}

fn warn_new_scans_not_saved(error: &DbError) {
	tracing::warn!(%error, "the need for a new NFT scan is not saved yet, retrying");
}

/// One change of what a recovery run depends on.
enum RunConditionChange {
	/// A session connected, was replaced or ended.
	Session,
	/// The host reported this status.
	Status(InstallationStatus),
}

/// Runs recovery while a session is active and this installation is the
/// active one. Each change drops the run before anything else happens, so a
/// dropped run cannot record an installation as finished after a new scan of
/// it became necessary, and never derives keys from the next session's seed.
async fn recover_while_active(deps: NftRecoveryDeps) {
	let mut changes = run_condition_changes(&deps);
	let mut status = InstallationStatus::Unknown;
	let mut next_change = changes.next().await;
	while let Some(change) = next_change {
		if let RunConditionChange::Status(reported) = change {
			status = reported;
		}
		if is_inactive(&status) {
			require_new_scans_until_saved(&deps.db).await;
		}
		next_change = recover_until_change(&deps, &status, &mut changes).await;
	}
}

/// The session and the installation status, now and after each change.
fn run_condition_changes(deps: &NftRecoveryDeps) -> BoxStream<'static, RunConditionChange> {
	let sessions = deps.session_state.subscribe().map(|_| RunConditionChange::Session);
	let statuses = deps.installation.active_installation_status().map(RunConditionChange::Status);
	stream::select(sessions, statuses).boxed()
}

/// Runs recovery when `status` and the session allow it, until the next of
/// `changes`, which it returns.
async fn recover_until_change(
	deps: &NftRecoveryDeps,
	status: &InstallationStatus,
	changes: &mut BoxStream<'static, RunConditionChange>,
) -> Option<RunConditionChange> {
	if *status != InstallationStatus::Active || deps.session_state.current().is_none() {
		return changes.next().await;
	}
	let run = core::pin::pin!(recover_until_done(deps));
	match future::select(changes.next(), run).await {
		Either::Left((change, _)) => change,
		Either::Right(((), next_change)) => next_change.await,
	}
}

/// Saves that every installation needs a new scan, retrying until the
/// database takes it.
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
	recover_installations(deps, pending, at).await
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

/// Walks the recorded purses and then the purse ids once across all of
/// `installations` at `at`, then records them all as finished. Every
/// installation shares one sequence of purse ids, so a purse counts as empty
/// only when it is empty under each.
async fn recover_installations(
	deps: &NftRecoveryDeps,
	installations: Vec<InstallationId>,
	at: H256,
) -> Result<(), NftRecoveryError> {
	if installations.is_empty() {
		return Ok(());
	}
	tracing::info!(installations = installations.len(), "NFT backup recovery scanning");
	let holdings = Arc::new(HoldingsAtBlock { chain: deps.chain.clone(), at });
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
