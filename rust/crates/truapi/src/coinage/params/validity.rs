//! How many blocks a transaction of the layer is valid for.

use super::{ChainConfig, ChainParams, UnsupportedRuntime};
use crate::chain::Heads;

/// The shortest validity window an era can encode, in blocks.
pub const SHORTEST_WINDOW: u32 = 4;

/// The longest validity window an era encodes exactly, in blocks. A longer one
/// can only start at some block numbers, so a transaction could not start at
/// the block its inputs were read at.
const LONGEST_WINDOW: u32 = 4_096;

/// Blocks added to each window, because the chain moves on while a transaction
/// is built and sent. Android adds as many.
const FINALITY_BUFFER: u64 = 5;

impl ChainParams {
	/// The validity window of a transaction that is born at the finalized block of
	/// `heads`, in blocks.
	///
	/// It covers [`ChainConfig::validity`] from the best block on, as on Android,
	/// and the blocks between the two heads on top. An era lasts a power of two
	/// blocks, so the window is rounded up to one.
	pub fn validity_window(&self, heads: &Heads) -> u32 {
		let config = &self.config;
		let finality_lag = heads.best.number.saturating_sub(heads.finalized.number);
		let validity = config.validity.as_secs().div_ceil(config.block_time.as_secs().max(1));
		let needed = validity + finality_lag + FINALITY_BUFFER;
		let needed = u32::try_from(needed).unwrap_or(u32::MAX);
		needed.min(config.longest_window).next_power_of_two()
	}
}

/// Checks that an era encodes the longest validity window exactly, and that a
/// claim with it ends within the maximum claim window (invariant 2).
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
