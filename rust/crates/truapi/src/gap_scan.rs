//! Finds what a seed holds under keys it derives in order, by reading them until a run of
//! empty ones.
//!
//! An index space is the keys of one purse under one installation. [`PurseScanner`] derives its
//! keys in batches through a [`KeyRange`], reads what they hold through a [`HoldingLookup`],
//! and stops where its [`IndexScan`] says. It scans many purses under every installation in a
//! list of [`PurseScanPass`]es: each pass takes purse ids from its own [`PurseScanIdGenerator`]
//! and may stop after a run of empty purses, a purse an earlier pass scanned is skipped, and
//! what each purse holds goes to a [`ScannedPursesStore`].
//!
//! With a [`ScanProgressStore`], a scan that was interrupted goes on where it stopped.

mod index_scan;

pub use index_scan::{GapScanConfig, IndexScan, IndexSpaceProgress, ScanPosition};

use core::{fmt::Display, num::NonZeroU32, ops::Range};
use std::{collections::HashSet, hash::Hash, mem, sync::Arc};

use futures::{
	StreamExt, TryStreamExt,
	stream::{self, BoxStream},
};

use crate::{installation::InstallationId, store::DbError};

/// Derives the keys of a purse's index space under one installation.
pub trait KeyRange: Send + Sync {
	/// The id of a purse.
	type PurseId;
	/// The key one index derives.
	type Key;

	/// The keys of `purse` allocated by `installation` at `indices`, one per index, in index
	/// order.
	fn derive_range(
		&self,
		purse: &Self::PurseId,
		installation: InstallationId,
		indices: Range<u32>,
	) -> anyhow::Result<Vec<Self::Key>>;
}

/// Reads what keys hold on chain.
#[async_trait::async_trait]
pub trait HoldingLookup: Send + Sync {
	/// The key a read takes.
	type Key: Sync;
	/// What a key holds.
	type Holding;

	/// What each of `keys` holds, in the same order, with `None` for a key that holds nothing.
	/// A failed read is an error, never an empty result.
	async fn read_holdings(&self, keys: &[Self::Key])
	-> anyhow::Result<Vec<Option<Self::Holding>>>;
}

/// How many installations of one purse are scanned at the same time.
const PARALLEL_INSTALLATIONS: usize = 4;

/// A key that holds something, with its index.
pub struct FoundKey<Key, Holding> {
	/// The key's index in its index space.
	pub index: u32,
	/// The key.
	pub key: Key,
	/// What it holds.
	pub holding: Holding,
}

/// Why a scan of one index space stopped before its end.
#[derive(Debug, derive_more::Display, derive_more::Error)]
enum GapScanError {
	/// A batch of keys could not be derived.
	#[display("deriving keys failed: {_0:#}")]
	Derive(#[error(not(source))] anyhow::Error),
	/// A batch of keys could not be read.
	#[display("reading holdings failed: {_0:#}")]
	Lookup(#[error(not(source))] anyhow::Error),
	/// A read returned a different number of results than keys it was given.
	#[display("a read of {keys} keys returned {results} results, expected one per key")]
	ResultCountMismatch {
		/// The number of keys read.
		keys: usize,
		/// The number of results returned.
		results: usize,
	},
}

/// The keys found in one index space, in index order.
type FoundKeys<Keys, Lookup> =
	Vec<FoundKey<<Keys as KeyRange>::Key, <Lookup as HoldingLookup>::Holding>>;

/// Derives the keys of `purse` under `installation` at `indices`, reads them, and returns those
/// that hold something, in index order.
async fn read_batch<Keys, Lookup>(
	keys: &Keys,
	purse: &Keys::PurseId,
	installation: InstallationId,
	lookup: &Lookup,
	indices: Range<u32>,
) -> Result<FoundKeys<Keys, Lookup>, GapScanError>
where
	Keys: KeyRange + ?Sized,
	Lookup: HoldingLookup<Key = Keys::Key> + ?Sized,
{
	let derived = keys
		.derive_range(purse, installation, indices.clone())
		.map_err(GapScanError::Derive)?;
	let holdings = lookup.read_holdings(&derived).await.map_err(GapScanError::Lookup)?;
	if holdings.len() != derived.len() {
		return Err(GapScanError::ResultCountMismatch {
			keys: derived.len(),
			results: holdings.len(),
		});
	}
	Ok(build_found_keys(indices, derived, holdings))
}

/// The keys of `derived`, at `indices`, whose entry in `holdings` holds something.
fn build_found_keys<Key, Holding>(
	indices: Range<u32>,
	derived: Vec<Key>,
	holdings: Vec<Option<Holding>>,
) -> Vec<FoundKey<Key, Holding>> {
	indices
		.zip(derived)
		.zip(holdings)
		.filter_map(|((index, key), holding)| Some(FoundKey { index, key, holding: holding? }))
		.collect()
}

/// Why a purse scan stopped before it finished.
#[derive(Debug, thiserror::Error)]
pub enum PurseScanError {
	/// A purse could not be scanned.
	#[error("scanning purse {purse} failed: {reason}")]
	Scan {
		/// The purse's id.
		purse: String,
		/// Why its scan failed.
		reason: String,
	},
	/// What a purse held could not be recorded.
	#[error(transparent)]
	Db(#[from] DbError),
}

/// The purse ids one pass scans, in order.
pub trait PurseScanIdGenerator<PurseId>: Send + Sync {
	/// A fresh stream of ids, taken each time the pass runs. It may wait before it yields, for
	/// example for metadata that names purses.
	fn purse_ids(&self) -> BoxStream<'static, PurseId>;
}

/// One pass of a purse scan.
pub struct PurseScanPass<PurseId> {
	/// Where the pass takes its purse ids from.
	pub purse_ids: Arc<dyn PurseScanIdGenerator<PurseId>>,
	/// Ends the pass once this many purses in a row that the pass scanned held nothing. `None`
	/// scans the whole stream, which must then end.
	pub stop_after_gap: Option<NonZeroU32>,
}

impl<PurseId> PurseScanPass<PurseId> {
	/// Whether `empty_run` purses in a row holding nothing end this pass.
	fn gap_reached(&self, empty_run: u32) -> bool {
		self.stop_after_gap.is_some_and(|gap| empty_run >= gap.get())
	}
}

/// What became of one purse id a pass took.
enum PurseScanOutcome {
	/// At least one of its keys holds something.
	Held,
	/// None of its keys holds anything.
	Empty,
	/// It was not scanned, because an earlier pass or an earlier id of this pass scanned it.
	Skipped,
}

/// Keeps what a purse scan finds.
#[async_trait::async_trait]
pub trait ScannedPursesStore<PurseId: Sync, Key: Sync, Holding: Sync>: Send + Sync {
	/// Records `purse` and the keys in `found`, all of `purse` under `installation`, keeping
	/// what is already recorded.
	///
	/// This is called once with all keys of an index space. A scanner that saves its progress
	/// calls it for each batch.
	async fn record_recovered_keys(
		&self,
		purse: &PurseId,
		installation: InstallationId,
		found: &[FoundKey<Key, Holding>],
	) -> Result<(), DbError>;
}

/// Keeps how far the scan of each index space has come.
#[async_trait::async_trait]
pub trait ScanProgressStore<PurseId: Sync>: Send + Sync {
	/// The saved progress of `purse` under `installation`, the default when none is saved.
	async fn read_progress(
		&self,
		purse: &PurseId,
		installation: InstallationId,
	) -> Result<IndexSpaceProgress, DbError>;

	/// Saves that the scan of `purse` under `installation` has come to `position`.
	async fn save_position(
		&self,
		purse: &PurseId,
		installation: InstallationId,
		position: ScanPosition,
	) -> Result<(), DbError>;
}

/// Scans purses under every installation and keeps what it finds.
pub struct PurseScanner<Keys: KeyRange + ?Sized, Lookup: ?Sized, Store> {
	keys: Arc<Keys>,
	holdings: Arc<Lookup>,
	installations: Vec<InstallationId>,
	store: Store,
	scan: IndexScan,
	/// Without it every scan starts at index 0.
	progress: Option<Arc<dyn ScanProgressStore<Keys::PurseId>>>,
}

impl<Keys: KeyRange + ?Sized, Lookup: ?Sized, Store> PurseScanner<Keys, Lookup, Store> {
	/// Scans each purse under every one of `installations`, deriving its keys through `keys`,
	/// reading them through `holdings` as `scan` sets, and keeping what it finds in `store`.
	/// A purse is empty only when it is empty under all of `installations`.
	pub fn new(
		keys: Arc<Keys>,
		holdings: Arc<Lookup>,
		installations: Vec<InstallationId>,
		store: Store,
		scan: IndexScan,
	) -> Self {
		Self { keys, holdings, installations, store, scan, progress: None }
	}

	/// The same scanner, which goes on from the progress in `progress` and saves its position
	/// there after each batch.
	pub fn with_saved_progress(self, progress: Arc<dyn ScanProgressStore<Keys::PurseId>>) -> Self {
		Self { progress: Some(progress), ..self }
	}
}

impl<Keys, Lookup, Store> PurseScanner<Keys, Lookup, Store>
where
	Keys: KeyRange + ?Sized,
	Keys::PurseId: Eq + Hash + Display + Send + Sync,
	Keys::Key: Send + Sync,
	Lookup: HoldingLookup<Key = Keys::Key> + ?Sized,
	Lookup::Holding: Send + Sync,
	Store: ScannedPursesStore<Keys::PurseId, Keys::Key, Lookup::Holding>,
{
	/// Runs `passes` in order, each over a fresh stream of its ids.
	///
	/// A purse id already scanned in this call, by an earlier pass or earlier in the same one,
	/// is skipped, and the skip resets the current pass's run of empty purses. A pass ends when
	/// its stream ends or its gap is reached, and takes no id after that. Fails at the first
	/// purse that cannot be scanned or recorded.
	pub async fn scan_purse_passes(
		&self,
		passes: &[PurseScanPass<Keys::PurseId>],
	) -> Result<(), PurseScanError> {
		let mut scanned = HashSet::new();
		for pass in passes {
			self.run_purse_pass(pass, &mut scanned).await?;
		}
		Ok(())
	}

	/// Runs one pass, adding each purse it scans to `scanned`.
	async fn run_purse_pass(
		&self,
		pass: &PurseScanPass<Keys::PurseId>,
		scanned: &mut HashSet<Keys::PurseId>,
	) -> Result<(), PurseScanError> {
		let mut purse_ids = pass.purse_ids.purse_ids();
		let mut empty_run = 0;
		while !pass.gap_reached(empty_run) &&
			let Some(purse) = purse_ids.next().await
		{
			let outcome = self.scan_unless_scanned(scanned, purse).await?;
			empty_run = adjust_empty_purses_gap_from_outcome(empty_run, outcome);
		}
		Ok(())
	}

	/// Scans `purse` and records it in `scanned`, or skips it when `scanned` already holds it.
	async fn scan_unless_scanned(
		&self,
		scanned: &mut HashSet<Keys::PurseId>,
		purse: Keys::PurseId,
	) -> Result<PurseScanOutcome, PurseScanError> {
		if scanned.contains(&purse) {
			return Ok(PurseScanOutcome::Skipped);
		}
		let outcome = self.scan_purse(&purse).await?;
		scanned.insert(purse);
		Ok(outcome)
	}

	/// Scans `purse` under each installation, records what it holds, and says whether it held
	/// anything under any of them. This includes what an interrupted scan has found there.
	async fn scan_purse(&self, purse: &Keys::PurseId) -> Result<PurseScanOutcome, PurseScanError> {
		let scans: Vec<_> = self
			.installations
			.iter()
			.map(|installation| self.scan_index_space(purse, *installation))
			.collect();
		let ends: Vec<ScanPosition> =
			stream::iter(scans).buffered(PARALLEL_INSTALLATIONS).try_collect().await?;
		let held_anything = ends.iter().any(|end| end.held_anything);
		Ok(if held_anything { PurseScanOutcome::Held } else { PurseScanOutcome::Empty })
	}

	/// Scans the keys of `purse` under `installation` in whole batches, records those that hold
	/// something, and returns the position it ends at.
	///
	/// A batch is always read whole, and what it finds past a gap is kept. Fails at the first
	/// batch that cannot be derived, read or recorded.
	async fn scan_index_space(
		&self,
		purse: &Keys::PurseId,
		installation: InstallationId,
	) -> Result<ScanPosition, PurseScanError> {
		let mut progress = self.read_progress(purse, installation).await?;
		// Without saved progress all of it is recorded in one write at the end.
		let mut unrecorded = Vec::new();
		while let Some(indices) = self.scan.next_batch_indices(&progress) {
			let hits = self.find_held_keys(purse, installation, indices.clone()).await?;
			let last_hit = hits.last().map(|hit| hit.index);
			progress.position = progress.position.advance_for_scan_result(indices, last_hit);
			unrecorded.extend(hits);
			if let Some(store) = &self.progress {
				// The keys are recorded before the position. A scan that stops in between reads
				// the batch again and loses nothing.
				self.record_found_keys(purse, installation, mem::take(&mut unrecorded)).await?;
				store.save_position(purse, installation, progress.position).await?;
			}
		}
		self.record_found_keys(purse, installation, unrecorded).await?;
		Ok(progress.position)
	}

	/// Where the scan of `purse` under `installation` starts.
	async fn read_progress(
		&self,
		purse: &Keys::PurseId,
		installation: InstallationId,
	) -> Result<IndexSpaceProgress, DbError> {
		match &self.progress {
			Some(store) => store.read_progress(purse, installation).await,
			None => Ok(IndexSpaceProgress::default()),
		}
	}

	/// Records the keys in `found`, if there are any.
	async fn record_found_keys(
		&self,
		purse: &Keys::PurseId,
		installation: InstallationId,
		found: FoundKeys<Keys, Lookup>,
	) -> Result<(), DbError> {
		if found.is_empty() {
			return Ok(());
		}
		self.store.record_recovered_keys(purse, installation, &found).await
	}

	/// The keys of `purse` under `installation` at `indices` that hold something.
	async fn find_held_keys(
		&self,
		purse: &Keys::PurseId,
		installation: InstallationId,
		indices: Range<u32>,
	) -> Result<FoundKeys<Keys, Lookup>, PurseScanError> {
		let found = read_batch(&*self.keys, purse, installation, &*self.holdings, indices).await;
		found.map_err(|error| PurseScanError::Scan {
			purse: purse.to_string(),
			reason: error.to_string(),
		})
	}
}

/// The run of empty purses after one more purse: an empty one adds to it, and one that held
/// something or was skipped resets it.
fn adjust_empty_purses_gap_from_outcome(empty_run: u32, outcome: PurseScanOutcome) -> u32 {
	match outcome {
		PurseScanOutcome::Empty => empty_run.saturating_add(1),
		PurseScanOutcome::Held | PurseScanOutcome::Skipped => 0,
	}
}

/// Yields the given purse ids in order.
pub struct ListedPurseIds<PurseId>(Vec<PurseId>);

impl<PurseId> ListedPurseIds<PurseId> {
	/// Yields `purse_ids` in the order given.
	pub fn new(purse_ids: Vec<PurseId>) -> Self {
		Self(purse_ids)
	}
}

impl<PurseId: Clone + Send + Sync + 'static> PurseScanIdGenerator<PurseId>
	for ListedPurseIds<PurseId>
{
	fn purse_ids(&self) -> BoxStream<'static, PurseId> {
		futures::stream::iter(self.0.clone()).boxed()
	}
}

/// Yields the purse ids of a range of numbers in order.
pub struct SequentialPurseIds(Range<u32>);

impl SequentialPurseIds {
	/// Yields the purse id of each number in `numbers`, in order.
	pub fn new(numbers: Range<u32>) -> Self {
		Self(numbers)
	}
}

impl<PurseId: From<u32> + Send + 'static> PurseScanIdGenerator<PurseId> for SequentialPurseIds {
	fn purse_ids(&self) -> BoxStream<'static, PurseId> {
		futures::stream::iter(self.0.clone().map(PurseId::from)).boxed()
	}
}

#[cfg(test)]
mod tests;
