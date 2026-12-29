//! [`ReadOrder`]: which of two reads of a coin that overlap is the newer one.

use std::collections::HashMap;

use crate::coinage::Asset;

/// Numbers the reads in the order in which they chose their blocks.
///
/// An import reads its coins while a round may still run at an older block. What the
/// import stored must not be replaced by what the round read before.
#[derive(Default)]
pub struct ReadOrder {
	/// The number of the read that began last.
	last_begun: u64,
	/// The number of the read that stored each coin last.
	stored_by: HashMap<Asset, u64>,
}

impl ReadOrder {
	/// The number of a read that chooses its block now, after every earlier one.
	pub fn begin_read(&mut self) -> u64 {
		self.last_begun += 1;
		self.last_begun
	}

	/// Whether a read that began after the read `read_number` has stored `coin` already.
	pub fn has_newer_read(&self, coin: &Asset, read_number: u64) -> bool {
		self.stored_by.get(coin).is_some_and(|stored_by| *stored_by > read_number)
	}

	/// Remembers that the read `read_number` stored `coins`.
	pub fn record_stored(&mut self, read_number: u64, coins: Vec<Asset>) {
		self.stored_by.extend(coins.into_iter().map(|coin| (coin, read_number)));
	}
}
