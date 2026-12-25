//! F4 · Wallet reconstruction: finds the coins and entries that the store does not
//! know, from the seed and the installation registry.
//!
//! F4 reconstructs assets, not operations (invariant 2). It adopts what the
//! finalized chain shows under the earlier installations of the seed, never advances
//! a counter, and lets a found entry wait out its dwell from the moment it is found
//! (invariant 3). The core's purse scanner in `gap_scan` walks the purses, and the
//! registry lists the installations (invariant 4).

mod asset_lookup;
mod index_keys;
mod recovered_assets;

use core::{iter, num::NonZeroU32};
use std::sync::Arc;

use parity_scale_codec::{Decode, Encode};
use rusqlite::Connection;
use subxt::utils::H256;

use self::{asset_lookup::AssetsAtBlock, recovered_assets::RecoveredAssets};
use super::{
	ChainParams, PurseId, Snapshot,
	assembly::AssetKeys,
	chain::CoinageChain,
	ledger::{
		self, add_installations, first_observed_at, highest_finalized, is_node_behind,
		mark_first_scan_done,
	},
	plugins::Seed,
};
use crate::{
	chain::{HashAndNumber, StorageWatchError},
	gap_scan::{
		GapScanConfig, IndexScan, ListedPurseIds, PurseScanError, PurseScanPass, PurseScanner,
		SequentialPurseIds,
	},
	installation::InstallationId,
	installation_registry::{RegisteredInstallations, RegistryReadError},
	platform::StackRun,
	runtime::{load_vrf, membership::MembersReader},
	store::{Db, DbError},
};

/// How far the scans read.
#[derive(Clone, Copy)]
pub struct ScanConfig {
	/// The scan of one purse under one installation with [`ScanDepth::Default`].
	pub recovery: IndexScan,
	/// The same with [`ScanDepth::Deep`]. It goes on where the last scan stopped.
	pub deep: IndexScan,
	/// The empty purses in a row that end the walk over purse identifiers.
	pub purse_gap: NonZeroU32,
}

/// The indices read in one request, as in both apps.
const INDICES_PER_READ: NonZeroU32 = NonZeroU32::new(500).expect("500 is not zero");

impl ScanConfig {
	/// The scans the core runs. The default one ends after more than 2,000 empty
	/// indices in a row, and a deep one reads 5,000 more.
	pub const SHIPPED: Self = Self {
		recovery: IndexScan::UntilGap(GapScanConfig {
			gap_size: 2000,
			batch_size: INDICES_PER_READ,
		}),
		deep: IndexScan::Batches {
			count: NonZeroU32::new(10).expect("10 is not zero"),
			batch_size: INDICES_PER_READ,
		},
		purse_gap: NonZeroU32::new(10).expect("10 is not zero"),
	};
}

/// Which purses a reconstruction scans. The main purse is always the first.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub enum Purses {
	/// The main purse and those the store knows, as in a deep search that the user starts.
	Known,
	/// The main purse and these.
	These(Vec<PurseId>),
	/// The purses of [`Self::Known`], and then the identifiers from zero
	/// upwards until [`ScanConfig::purse_gap`] purses in a row are empty.
	Walk,
}

/// How far a reconstruction reads the indices of each purse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum ScanDepth {
	/// Until a gap. What an earlier scan read is not read again.
	Default,
	/// A fixed number of indices past where the last scan stopped.
	Deep,
}

/// What a reconstruction scans. B4 stores it as the arguments of the operation.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct ReconstructionScope {
	/// The purses.
	pub purses: Purses,
	/// How far each is read.
	pub depth: ScanDepth,
}

impl ReconstructionScope {
	/// What the first scan of an installation covers (invariant 5).
	pub const FIRST_SCAN: Self = Self { purses: Purses::Walk, depth: ScanDepth::Default };
}

/// What a reconstruction reads and writes.
pub struct ReconstructionDeps {
	/// The shared store.
	pub store: Db,
	/// The recovery phrase's entropy, which derives the keys that are read.
	pub seed: Arc<dyn Seed>,
	/// Reads of the coinage pallet, which the People chain runs.
	pub chain: Arc<dyn CoinageChain>,
	/// Reads of the members pallet of the People chain, which holds the recycler
	/// rings.
	pub members: Arc<dyn MembersReader>,
	/// The People chain's genesis.
	pub people_genesis: H256,
	/// The run of the stack that the People chain belongs to.
	pub stack_run: StackRun,
	/// The installations that the seed registered. None when the stack names no
	/// contract that lists them.
	pub registered: Option<Arc<RegisteredInstallations>>,
	/// How far the scans read, [`ScanConfig::SHIPPED`] outside tests.
	pub scan_config: ScanConfig,
}

/// Why a reconstruction stopped. The next one goes on where it stopped.
#[must_use]
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
pub enum ReconstructError {
	/// The seed or the ring-VRF operations are unavailable.
	#[display("the keys are unavailable")]
	Keys,
	/// The registry could not be read.
	#[display("the installations of the seed could not be read: {_0}")]
	Registry(RegistryReadError),
	/// The chain's heads, or the time of the finalized one, could not be read.
	#[display("the chain's heads could not be read: {_0}")]
	Heads(StorageWatchError),
	/// The node's finalized block is below one that observation has seen. The node
	/// still syncs, and a key that it shows as empty can hold value.
	#[display("the node's finalized block {finalized} is below block {highest_seen} seen before")]
	#[from(skip)]
	NodeBehind {
		/// The node's finalized block.
		finalized: u64,
		/// The highest finalized block that observation has seen.
		highest_seen: u32,
	},
	/// The node's finalized block is too old. The node still syncs, or a transaction from
	/// before a reinstall can still land.
	#[display("the finalized block is from {block_time}, and a scan needs one from {needed}")]
	#[from(skip)]
	BlockTooOld {
		/// The time of the finalized block, in Unix seconds.
		block_time: u64,
		/// The time that the finalized block has to reach, in Unix seconds.
		needed: u64,
	},
	/// A purse could not be scanned.
	Scan(PurseScanError),
	/// The store failed.
	Store(DbError),
}

/// Reads which installations the seed registered and adds those that B2 does not
/// know. Without a contract that lists them there is nothing to add.
pub async fn learn_installations(deps: &ReconstructionDeps) -> Result<(), ReconstructError> {
	let Some(registered) = &deps.registered else { return Ok(()) };
	let listed = registered.read_finalized_installations().await?;
	let listed: Vec<InstallationId> = listed.into_iter().collect();
	deps.store.write(move |tx| add_installations(tx, &listed)).await?;
	Ok(())
}

/// Scans `scope` under every earlier installation, those registered since the last
/// read of the registry included, and records what it finds in B2.
///
/// When the registry cannot be read, the installations that B2 knows are still
/// scanned.
pub async fn reconstruct(
	deps: &ReconstructionDeps,
	scope: &ReconstructionScope,
	params: &ChainParams,
	now: u64,
) -> Result<(), ReconstructError> {
	if let Err(error) = learn_installations(deps).await {
		tracing::warn!(%error, "a coinage reconstruction scans only the installations already known");
	}
	let view = deps.store.read(ledger::snapshot).await?;
	let known = view.installations().iter().map(|(installation, _)| *installation).collect();
	Reconstruction { deps, view, params, now }.scan(scope, known).await
}

/// The default reconstruction (invariant 5): gives every earlier installation that
/// B2 knows its first scan, unless it had one. [`learn_installations`] tells B2 about
/// them, and `maintenance::time_until_default_reconstruction` says when the scan may
/// start.
pub async fn reconstruct_default(
	deps: &ReconstructionDeps,
	params: &ChainParams,
	now: u64,
) -> Result<(), ReconstructError> {
	let view = deps.store.read(ledger::snapshot).await?;
	let not_scanned = view
		.installations()
		.iter()
		.filter(|(_, progress)| !progress.first_scan_done)
		.map(|(installation, _)| *installation)
		.collect();
	let scope = ReconstructionScope::FIRST_SCAN;
	Reconstruction { deps, view, params, now }.scan(&scope, not_scanned).await
}

/// One reconstruction, at the finalized block of its start.
struct Reconstruction<'a> {
	deps: &'a ReconstructionDeps,
	view: Snapshot,
	params: &'a ChainParams,
	now: u64,
}

impl Reconstruction<'_> {
	/// Scans `scope` under all of `installations`.
	///
	/// All installations number their purses in one shared sequence. A purse therefore
	/// counts as empty only when it is empty under every one of them. A failure stops
	/// the scan of all, and the positions in B2 keep what it covered.
	async fn scan(
		&self,
		scope: &ReconstructionScope,
		installations: Vec<InstallationId>,
	) -> Result<(), ReconstructError> {
		if installations.is_empty() {
			return Ok(());
		}
		let scanner = self.open_scanner(scope.depth, installations.clone()).await?;
		tracing::info!(installations = installations.len(), ?scope, "coinage reconstruction scans");
		scanner.scan_purse_passes(&self.scan_passes(&scope.purses)).await?;
		if scope.purses == Purses::Walk {
			mark_first_scans_done(&self.deps.store, installations).await?;
		}
		tracing::info!("coinage reconstruction finished");
		Ok(())
	}

	/// A scanner of `installations` at the finalized block of this moment.
	async fn open_scanner(
		&self,
		depth: ScanDepth,
		installations: Vec<InstallationId>,
	) -> Result<PurseScanner<AssetKeys, AssetsAtBlock, RecoveredAssets>, ReconstructError> {
		let Self { deps, params, now, .. } = *self;
		let block = choose_block(deps, params, now).await?;
		let keys = load_keys(deps).await?;
		let lookup = AssetsAtBlock::new(deps, block.hash, keys.clone(), params.clone());
		let page_size = params.config().ring_page_size;
		let store = RecoveredAssets::new(deps.store.clone(), block.into(), now, page_size);
		let scan = match depth {
			ScanDepth::Default => deps.scan_config.recovery,
			ScanDepth::Deep => deps.scan_config.deep,
		};
		Ok(PurseScanner::new(Arc::new(keys), Arc::new(lookup), installations, store, scan))
	}

	/// The passes over `purses`: the main purse and those with a known identifier, and
	/// then the walk. The scanner skips a purse that an earlier pass scanned.
	fn scan_passes(&self, purses: &Purses) -> Vec<PurseScanPass<PurseId>> {
		let named = match purses {
			Purses::These(listed) => listed.clone(),
			Purses::Known | Purses::Walk => self.view.purses().map(|purse| purse.id).collect(),
		};
		let main_first = iter::once(PurseId::MAIN).chain(named).collect();
		let named_pass = PurseScanPass {
			purse_ids: Arc::new(ListedPurseIds::new(main_first)),
			stop_after_gap: None,
		};
		let walk = PurseScanPass {
			purse_ids: Arc::new(SequentialPurseIds::new(0..PurseId::MAIN.0)),
			stop_after_gap: Some(self.deps.scan_config.purse_gap),
		};
		if *purses == Purses::Walk { vec![named_pass, walk] } else { vec![named_pass] }
	}
}

/// The finalized block to scan at. Fails on a node that observation has seen a higher
/// finalized block than, and on one whose finalized block is too old.
async fn choose_block(
	deps: &ReconstructionDeps,
	params: &ChainParams,
	now: u64,
) -> Result<HashAndNumber, ReconstructError> {
	let run = deps.stack_run.clone();
	let read = move |conn: &Connection| {
		Ok((highest_finalized(conn, &run)?, first_observed_at(conn, &run)?))
	};
	let (highest_seen, first_observed_at) = deps.store.read(read).await?;
	let block = deps.chain.heads().await?.finalized;
	if is_node_behind(block.number, highest_seen) {
		return Err(ReconstructError::NodeBehind { finalized: block.number, highest_seen });
	}
	let needed = find_earliest_block_time(first_observed_at, now, params);
	let block_time = deps.chain.time_at(block.hash).await?;
	if block_time < needed {
		return Err(ReconstructError::BlockTooOld { block_time, needed });
	}
	Ok(block)
}

/// The time that a finalized block has to reach before a scan reads at it, in Unix
/// seconds. No later scan reads the same keys again, so what an older block does not show
/// yet would be lost.
///
/// The block may lag behind the clock by the longest validity of a transaction, which is
/// much more than finality takes. A node that still syncs lags more. The block also has to
/// be that much newer than the first observation of this store, because until then a
/// transaction from before a reinstall can land. The number of blocks since then does not
/// tell when the first one came from a node that was far behind.
fn find_earliest_block_time(first_observed_at: Option<u64>, now: u64, params: &ChainParams) -> u64 {
	let longest_validity = params.config().longest_validity().as_secs();
	let oldest_recent = now.saturating_sub(longest_validity);
	let after_old_transactions = first_observed_at.map_or(0, |at| at + longest_validity);
	oldest_recent.max(after_old_transactions)
}

async fn load_keys(deps: &ReconstructionDeps) -> Result<AssetKeys, ReconstructError> {
	let entropy = deps.seed.entropy().ok_or(ReconstructError::Keys)?;
	let vrf = load_vrf().await.map_err(|_| ReconstructError::Keys)?;
	Ok(AssetKeys::new(entropy, vrf))
}

/// Records that the first scan of each of `installations` has completed.
async fn mark_first_scans_done(
	store: &Db,
	installations: Vec<InstallationId>,
) -> Result<(), DbError> {
	store
		.write(move |tx| {
			installations
				.iter()
				.try_for_each(|installation| mark_first_scan_done(tx, *installation))
		})
		.await
}

#[cfg(test)]
mod tests;
