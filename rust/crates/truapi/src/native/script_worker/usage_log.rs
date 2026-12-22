//! Chooses which of a worker's usage readings become a line in the device's log.

use truapi_worker::EngineUsage;

/// Bytes of memory growth that are worth a new line.
const MEMORY_STEP_BYTES: u64 = 4 << 20;

/// Levels of deeper nesting that are worth a new line.
const CALL_STEP: u32 = 500;

/// One worker's readings, so that its growth is a line per step and not a line per turn.
#[derive(Default)]
pub struct UsageLog {
	latest: Option<EngineUsage>,
	logged: Option<EngineUsage>,
}

impl UsageLog {
	/// Take a reading, and return it if it is the first or a step past the last one
	/// returned.
	pub fn grown(&mut self, usage: EngineUsage) -> Option<EngineUsage> {
		self.latest = Some(usage);
		let grew = self.logged.is_none_or(|logged| {
			usage.memory_bytes >= logged.memory_bytes + MEMORY_STEP_BYTES ||
				usage.deepest_call >= logged.deepest_call + CALL_STEP
		});
		if grew {
			self.logged = self.latest;
		}
		grew.then_some(usage)
	}

	/// The latest reading, if it was not returned yet, for a worker that ended.
	pub fn unlogged(&mut self) -> Option<EngineUsage> {
		let unlogged = self.latest.filter(|latest| self.logged != Some(*latest));
		self.logged = self.latest;
		unlogged
	}
}

#[cfg(test)]
mod tests;
