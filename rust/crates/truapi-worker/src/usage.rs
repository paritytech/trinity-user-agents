//! How much of its engine's bounds a worker has used, reported as it grows.

use core::fmt;

/// Bytes of memory growth that are worth a new line.
const MEMORY_STEP_BYTES: u64 = 1 << 20;

/// Levels of deeper nesting that are worth a new line.
const CALL_STEP: u32 = 250;

/// What a guest has used of the bounds its engine holds it to. Neither figure ever
/// falls: an engine reports the most its guest has reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineUsage {
	/// Bytes of memory the guest holds, script heap included.
	pub memory_bytes: u64,
	/// Bytes its memory may grow to.
	pub memory_limit_bytes: u64,
	/// Deepest its calls have nested.
	pub deepest_call: u32,
	/// How deep its calls may nest.
	pub call_limit: u32,
}

impl fmt::Display for EngineUsage {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(
			f,
			"the worker's memory reached {:.1} of {:.1} MiB, and its calls nested {} deep of {}",
			mebibytes(self.memory_bytes),
			mebibytes(self.memory_limit_bytes),
			self.deepest_call,
			self.call_limit
		)
	}
}

#[expect(clippy::cast_precision_loss, reason = "a size for a log line, to one decimal")]
fn mebibytes(bytes: u64) -> f64 {
	bytes as f64 / f64::from(1_u32 << 20)
}

/// Decides which usage readings become a log line, so a worker's growth is one line per
/// step and not one per turn.
#[derive(Default)]
pub struct UsageReport {
	reported: Option<EngineUsage>,
}

impl UsageReport {
	/// `usage` if it grew a step past the last reading returned, or is the first.
	pub fn grown(&mut self, usage: EngineUsage) -> Option<EngineUsage> {
		let grew = self.reported.is_none_or(|reported| {
			usage.memory_bytes >= reported.memory_bytes + MEMORY_STEP_BYTES ||
				usage.deepest_call >= reported.deepest_call + CALL_STEP
		});
		grew.then(|| self.note(usage))
	}

	/// `usage` if it differs at all from the last reading returned, for a worker that
	/// is ending.
	pub fn last(&mut self, usage: EngineUsage) -> Option<EngineUsage> {
		(self.reported != Some(usage)).then(|| self.note(usage))
	}

	fn note(&mut self, usage: EngineUsage) -> EngineUsage {
		self.reported = Some(usage);
		usage
	}
}

#[cfg(test)]
mod tests;
