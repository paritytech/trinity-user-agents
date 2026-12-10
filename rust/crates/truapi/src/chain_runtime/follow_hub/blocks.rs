//! The hub's record of the blocks its follow has reported: plain data with no
//! IO.
//!
//! Pinned blocks and the heads belong to one follow and end with it. The
//! finalized list outlives it, so a reader of a listed height still gets an
//! answer while the hub reopens.

use core::time::Duration;
use std::collections::{BTreeMap, HashMap};

use subxt::utils::H256;

use super::At;
use crate::chain::{HashAndNumber, Heads, WatchedHead};

/// How many finalized blocks the record keeps by number and hash.
pub const FINALIZED_LIST_LENGTH: usize = 512;

/// What an [`At`] names on the current follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolved {
	/// A pinned block.
	Pinned(HashAndNumber),
	/// A block the follow does not pin and will not report.
	Unknown,
	/// Nothing yet, since the follow may still report it.
	Wait,
}

/// What the record knows of the block at one height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtHeight {
	/// The block there: a finalized one, or the one on the best chain above
	/// the finalized block.
	Block(H256),
	/// No block yet, since the height is above the best block.
	AboveBest,
	/// A height the record does not hold.
	Unread,
}

/// One block the current follow has reported and the hub has not unpinned.
struct PinnedBlock {
	number: u64,
	parent: H256,
	/// The spec version of its runtime, when the follow reported a readable
	/// one.
	spec_version: Option<u32>,
	leases: usize,
	/// When the block was finalized past or pruned.
	released_at: Option<Duration>,
}

/// Every block the current follow pins, and the heads and finalized blocks
/// the hub has seen on any follow.
#[derive(Default)]
pub struct Blocks {
	pinned: HashMap<H256, PinnedBlock>,
	/// Whether the current follow has reported its heads.
	following: bool,
	finalized: Option<HashAndNumber>,
	best: Option<HashAndNumber>,
	finalized_list: BTreeMap<u64, H256>,
}

impl Blocks {
	/// Starts a follow's record from `block`, the newest hash of its
	/// `initialized` event, which is both its finalized and its best block.
	pub fn initialized(&mut self, block: HashAndNumber, parent: H256, spec_version: Option<u32>) {
		self.pinned.clear();
		self.pinned.insert(
			block.hash,
			PinnedBlock {
				number: block.number,
				parent,
				spec_version,
				leases: 0,
				released_at: None,
			},
		);
		self.following = true;
		self.finalized = Some(block);
		self.best = Some(block);
		self.note_finalized(block);
	}

	/// Drops every pinned block, as when their follow ends.
	pub fn end_generation(&mut self) {
		self.pinned.clear();
		self.following = false;
	}

	/// Records a `newBlock`, numbered one past its parent and with its
	/// parent's spec version unless the block announced a runtime, whose spec
	/// version is `announced`. `None` when the record does not hold the
	/// parent.
	pub fn new_block(
		&mut self,
		hash: H256,
		parent: H256,
		announced: Option<Option<u32>>,
	) -> Option<HashAndNumber> {
		let parent_block = self.pinned.get(&parent)?;
		let number = parent_block.number + 1;
		let spec_version = announced.unwrap_or(parent_block.spec_version);
		self.pinned.insert(
			hash,
			PinnedBlock { number, parent, spec_version, leases: 0, released_at: None },
		);
		Some(HashAndNumber { hash, number })
	}

	/// Moves the best block to `hash`. `None` when the record does not hold it.
	pub fn best_changed(&mut self, hash: H256) -> Option<HashAndNumber> {
		let best = self.pinned_block(hash)?;
		self.best = Some(best);
		Some(best)
	}

	/// Records a `finalized` event at `now`, and returns the blocks it
	/// finalized, oldest first. Each earlier finalized block is finalized past
	/// from `now`, and each of `pruned` is pruned from `now`. `None`, with
	/// nothing recorded, when the record does not hold one of `finalized`.
	pub fn finalized(
		&mut self,
		finalized: &[H256],
		pruned: &[H256],
		now: Duration,
	) -> Option<Vec<HashAndNumber>> {
		let reported: Vec<HashAndNumber> =
			finalized.iter().map(|hash| self.pinned_block(*hash)).collect::<Option<_>>()?;
		for block in &reported {
			if let Some(previous) = self.finalized.replace(*block) &&
				previous.hash != block.hash
			{
				self.release(previous.hash, now);
			}
			self.note_finalized(*block);
		}
		for hash in pruned {
			self.release(*hash, now);
		}
		Some(reported)
	}

	/// What `at` names on the current follow.
	pub fn resolve(&self, at: At) -> Resolved {
		if !self.following {
			// A block below the last follow's finalized block is read on
			// the legacy path rather than waited for across the gap.
			return match at {
				At::Block(block)
					if self.finalized.is_some_and(|head| block.number < head.number) =>
				{
					Resolved::Unknown
				},
				_ => Resolved::Wait,
			};
		}
		let pinned = |head: Option<HashAndNumber>| {
			head.filter(|head| self.pinned.contains_key(&head.hash))
				.map_or(Resolved::Wait, Resolved::Pinned)
		};
		match at {
			At::Best => pinned(self.best),
			At::Finalized => pinned(self.finalized),
			At::Block(block) => match self.pinned_block(block.hash) {
				Some(pinned) => Resolved::Pinned(pinned),
				None if self.finalized.is_some_and(|head| block.number <= head.number) => {
					Resolved::Unknown
				},
				None => Resolved::Wait,
			},
		}
	}

	/// Counts one more lease on `hash`.
	pub fn lease(&mut self, hash: H256) {
		if let Some(block) = self.pinned.get_mut(&hash) {
			block.leases += 1;
		}
	}

	/// Counts one lease fewer on `hash`.
	pub fn release_lease(&mut self, hash: H256) {
		if let Some(block) = self.pinned.get_mut(&hash) {
			block.leases = block.leases.saturating_sub(1);
		}
	}

	/// Forgets and returns every block to unpin at `now`: finalized past or
	/// pruned for at least `kept_for`, with no lease. Lowest number first.
	pub fn take_due(&mut self, now: Duration, kept_for: Duration) -> Vec<H256> {
		let mut due: Vec<(u64, H256)> = self
			.pinned
			.iter()
			.filter(|(_, block)| {
				block.leases == 0 &&
					block.released_at.is_some_and(|released_at| released_at + kept_for <= now)
			})
			.map(|(hash, block)| (block.number, *hash))
			.collect();
		due.sort_unstable();
		due.into_iter()
			.map(|(_, hash)| {
				self.pinned.remove(&hash);
				hash
			})
			.collect()
	}

	/// The current follow's finalized and best blocks, once it has reported
	/// its heads.
	pub fn heads(&self) -> Option<Heads> {
		Some(Heads {
			finalized: self.head(WatchedHead::Finalized)?,
			best: self.head(WatchedHead::Best)?,
		})
	}

	/// The current follow's head of `kind`, once it has reported its heads.
	pub fn head(&self, kind: WatchedHead) -> Option<HashAndNumber> {
		if !self.following {
			return None;
		}
		match kind {
			WatchedHead::Best => self.best,
			WatchedHead::Finalized => self.finalized,
		}
	}

	/// The spec version of the runtime of the pinned block `hash`, when the
	/// follow reported a readable one.
	pub fn spec_version(&self, hash: H256) -> Option<u32> {
		self.pinned.get(&hash)?.spec_version
	}

	/// The parent of the pinned block `hash`.
	fn parent(&self, hash: H256) -> Option<H256> {
		self.pinned.get(&hash).map(|block| block.parent)
	}

	/// The block at `number`: from the finalized list, else from the current
	/// follow's best chain walked back through its parents.
	pub fn at_height(&self, number: u64) -> AtHeight {
		if let Some(hash) = self.finalized_list.get(&number) {
			return AtHeight::Block(*hash);
		}
		let (true, Some(finalized), Some(best)) = (self.following, self.finalized, self.best)
		else {
			return AtHeight::Unread;
		};
		if number > best.number {
			return AtHeight::AboveBest;
		}
		if number <= finalized.number {
			return AtHeight::Unread;
		}
		let mut block = best;
		while block.number > number {
			let Some(parent) = self.parent(block.hash) else { return AtHeight::Unread };
			block = HashAndNumber { hash: parent, number: block.number - 1 };
		}
		if self.pinned.contains_key(&block.hash) {
			AtHeight::Block(block.hash)
		} else {
			AtHeight::Unread
		}
	}

	/// The number of the block `hash`, while the follow pins it or the
	/// finalized list holds it.
	pub fn number_of(&self, hash: H256) -> Option<u64> {
		self.pinned_block(hash).map(|block| block.number).or_else(|| {
			self.finalized_list
				.iter()
				.find_map(|(number, listed)| (*listed == hash).then_some(*number))
		})
	}

	fn pinned_block(&self, hash: H256) -> Option<HashAndNumber> {
		self.pinned.get(&hash).map(|block| HashAndNumber { hash, number: block.number })
	}

	/// Adds `block` to the finalized list, dropping the lowest past its
	/// length. A block below a full list is left out, since it would be the
	/// one dropped.
	pub fn note_finalized(&mut self, block: HashAndNumber) {
		let lowest = self.finalized_list.first_key_value().map(|(number, _)| *number);
		if self.finalized_list.len() >= FINALIZED_LIST_LENGTH &&
			lowest.is_some_and(|lowest| block.number < lowest)
		{
			return;
		}
		self.finalized_list.insert(block.number, block.hash);
		while self.finalized_list.len() > FINALIZED_LIST_LENGTH {
			self.finalized_list.pop_first();
		}
	}

	/// Marks `hash` finalized past or pruned from `now`, unless it already is.
	fn release(&mut self, hash: H256, now: Duration) {
		if let Some(block) = self.pinned.get_mut(&hash) {
			block.released_at.get_or_insert(now);
		}
	}
}
