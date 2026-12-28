//! How many blocks a transaction of the layer is valid for.

use super::{ChainConfig, ChainParams, UnsupportedRuntime};
use crate::chain::Heads;

/// The shortest validity window an era can encode, in blocks.
const SHORTEST_WINDOW: u32 = 4;

/// The longest validity window an era encodes exactly, in blocks. A longer one
/// can only start at some block numbers, so a transaction could not start at
/// the block its inputs were read at.
const LONGEST_WINDOW: u32 = 4_096;

/// Blocks added to each window, because the chain moves on while a transaction
/// is built and sent.
const FINALITY_BUFFER: u64 = 5;

impl ChainParams {
	/// The validity window of a transaction that is born at the finalized block of
	/// `heads`, in blocks.
	///
	/// It covers [`ChainConfig::validity`] from the best block on, and the blocks
	/// between the two heads on top. An era lasts a power of two blocks, so the window is
	/// rounded up to one.
	pub fn validity_window(&self, heads: &Heads) -> u32 {
		let config = &self.config;
		let finality_lag = heads.best.number.saturating_sub(heads.finalized.number);
		let validity = config.validity.as_secs().div_ceil(config.block_time.as_secs().max(1));
		let needed = validity + finality_lag + FINALITY_BUFFER;
		let needed = u32::try_from(needed).unwrap_or(u32::MAX);
		needed.min(config.longest_window).next_power_of_two()
	}

	/// [`Self::validity_window`] of a transaction that is built at `now` and must not land
	/// after `deadline`, both in Unix seconds. It is halved until it ends before that. An
	/// era cannot be shorter than [`SHORTEST_WINDOW`], so the last blocks before the
	/// deadline are an exception.
	pub fn validity_window_before(&self, deadline: u64, heads: &Heads, now: u64) -> u32 {
		let block_time = self.config.block_time.as_secs();
		let ends_late = |window: u32| now + u64::from(window) * block_time > deadline;
		let mut window = self.validity_window(heads);
		while window > SHORTEST_WINDOW && ends_late(window) {
			window /= 2;
		}
		window
	}
}

/// Checks that an era encodes the longest validity window exactly, and that a
/// claim with it ends within the maximum claim window.
pub fn check_longest_window(config: &ChainConfig) -> Result<(), UnsupportedRuntime> {
	let window = config.longest_window;
	if !window.is_power_of_two() || !(SHORTEST_WINDOW..=LONGEST_WINDOW).contains(&window) {
		return Err(UnsupportedRuntime::new(format!(
			"the longest validity window is {window} blocks, not a power of two from {SHORTEST_WINDOW} to {LONGEST_WINDOW}"
		)));
	}
	if window > config.max_claim_window {
		let maximum = config.max_claim_window;
		return Err(UnsupportedRuntime::new(format!(
			"the longest validity window is {window} blocks, above the maximum claim window of {maximum}"
		)));
	}
	Ok(())
}
