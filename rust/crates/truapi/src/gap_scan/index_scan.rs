//! How far a scan of one index space reads, and how far it has come.

use core::{num::NonZeroU32, ops::Range};

/// How a scan of one index space reads its keys and when it ends.
#[derive(Clone, Copy)]
pub struct GapScanConfig {
	/// The scan ends once more than this many keys in a row have held nothing.
	pub gap_size: u32,
	/// The number of keys derived and read in one batch.
	pub batch_size: NonZeroU32,
}

/// When a scan of one index space ends.
#[derive(Clone, Copy)]
pub enum IndexScan {
	/// After a run of keys that hold nothing.
	UntilGap(GapScanConfig),
	/// This many batches past the last key that a finished scan has read, whatever the keys
	/// hold. It starts at index 0 as every scan, because a key that held nothing then can hold
	/// something now.
	PastFinishedScans {
		/// The number of batches.
		batches: NonZeroU32,
		/// The number of keys derived and read in one batch.
		batch_size: NonZeroU32,
	},
}

impl IndexScan {
	/// The indices of the next batch of an index space with this `progress`. `None` once the
	/// scan ends or no index is left.
	pub fn next_batch_indices(&self, progress: &IndexSpaceProgress) -> Option<Range<u32>> {
		let ScanPosition { next_index, empty_run, .. } = progress.position;
		let (has_ended, batch_size) = match self {
			Self::UntilGap(config) => (empty_run > config.gap_size, config.batch_size),
			Self::PastFinishedScans { batches, batch_size } => {
				let new_keys = batches.saturating_mul(*batch_size).get();
				let end = progress.finished_scans_end.saturating_add(new_keys);
				(next_index >= end, *batch_size)
			},
		};
		if has_ended || next_index == u32::MAX {
			return None;
		}
		Some(next_index..next_index.saturating_add(batch_size.get()))
	}
}

impl From<GapScanConfig> for IndexScan {
	fn from(config: GapScanConfig) -> Self {
		Self::UntilGap(config)
	}
}

/// How far a scan of one index space has come. The default is the start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanPosition {
	/// The next index to read.
	pub next_index: u32,
	/// The keys in a row that held nothing, up to `next_index`.
	pub empty_run: u32,
	/// Whether any key before `next_index` held something.
	pub held_anything: bool,
}

impl ScanPosition {
	/// The position after reading `scanned_indices`, in which `last_hit` is the highest index
	/// that held something, if any did.
	pub fn advance_for_scan_result(
		&self,
		scanned_indices: Range<u32>,
		last_hit: Option<u32>,
	) -> Self {
		let empty_run = match last_hit {
			Some(hit) => scanned_indices.end - hit - 1,
			None => self.empty_run.saturating_add(scanned_indices.end - scanned_indices.start),
		};
		Self {
			next_index: scanned_indices.end,
			empty_run,
			held_anything: self.held_anything || last_hit.is_some(),
		}
	}
}

/// What is known about the scans of one index space. The default is a space that was never
/// scanned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexSpaceProgress {
	/// How far the scan has come that has not finished yet.
	pub position: ScanPosition,
	/// The index after the last one that a finished scan has read.
	pub finished_scans_end: u32,
}
