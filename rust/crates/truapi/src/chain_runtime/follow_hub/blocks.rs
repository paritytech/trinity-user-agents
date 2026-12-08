//! The hub's record of the blocks its follow has reported: plain data with no
//! IO.
//!
//! Pinned blocks and the heads belong to one follow and end with it. The
//! finalized list and the scan record outlive it, so a reader of a recorded
//! block still gets an answer while the hub reopens.
//!
//! The scan record holds what the hub read of the finalized blocks its holds
//! asked for. A hold keeps blocks from its floor up and has blocks scanned up
//! to its last one, and the record drops whatever no hold keeps.

use core::{mem, time::Duration};
use std::{
	collections::{BTreeMap, HashMap},
	sync::Arc,
};

use subxt::utils::H256;

use super::At;
use crate::chain::{HashAndNumber, Heads, WatchedHead};

/// How many finalized blocks the record keeps by number and hash.
pub const FINALIZED_LIST_LENGTH: usize = 512;

/// How many finalized blocks past the head it opened at a hold with no last
/// block has scanned.
pub const OPEN_HOLD_LENGTH: u64 = 256;

/// What the hub read of one finalized block under a hold.
#[derive(Debug, PartialEq, Eq)]
pub struct ScannedBlock {
	/// The block read.
	pub block: HashAndNumber,
	/// The hash of each extrinsic in its body, in block order.
	pub extrinsics: Vec<H256>,
	/// Its encoded `System.Events`, empty when the entry is absent.
	pub events: Vec<u8>,
	/// The spec version of the runtime that produced it, when the follow
	/// reported a readable one.
	pub spec_version: Option<u32>,
}

/// One standing request to scan finalized blocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hold {
	/// The lowest block the holder asked to keep.
	pub from: Option<u64>,
	/// The last block to scan. `None` while the hold is open.
	pub until: Option<u64>,
	/// The finalized block when the hold opened, which an open hold keeps
	/// from. `None` once the hold has a last block, and while no finalized
	/// block is known yet.
	pub opened_at: Option<u64>,
}

impl Hold {
	/// A hold open from `newest`, the finalized block now, or from the first
	/// one reported when there is none yet.
	pub fn open(newest: Option<u64>) -> Self {
		Self { from: None, until: None, opened_at: newest }
	}

	/// Moves the floor to `from` and the last block to `until`. With no
	/// `until` the hold is open: it also keeps from the finalized block it
	/// opened at, which is `newest`, the finalized block now, unless it was
	/// open already.
	pub fn update(&mut self, from: Option<u64>, until: Option<u64>, newest: Option<u64>) {
		self.opened_at = match until {
			Some(_) => None,
			None if self.until.is_none() => self.opened_at.or(newest),
			None => newest,
		};
		self.from = from;
		self.until = until;
	}

	/// The lowest block the hold keeps, when it keeps any.
	pub fn floor(&self) -> Option<u64> {
		match (self.from, self.opened_at) {
			(Some(from), Some(opened_at)) => Some(from.min(opened_at)),
			(from, opened_at) => from.or(opened_at),
		}
	}

	/// Whether the hold has the finalized block at `number` scanned.
	pub fn wants(&self, number: u64) -> bool {
		self.floor().is_some_and(|floor| floor <= number) &&
			self.last().is_some_and(|last| number <= last)
	}

	/// The last block the hold has scanned.
	fn last(&self) -> Option<u64> {
		self.until
			.or_else(|| self.opened_at.map(|opened_at| opened_at.saturating_add(OPEN_HOLD_LENGTH)))
	}
}

/// The runtime of a reported block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockRuntime {
	/// A runtime the node could read.
	Valid {
		/// Its spec version, which names its metadata.
		spec_version: u32,
	},
	/// A runtime the node could not read, with its error.
	Invalid(String),
	/// The follow reported none.
	Unknown,
}

/// What an [`At`] names on the current follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolved {
	/// A pinned block.
	Pinned(HashAndNumber),
	/// A block the follow will never report.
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
	runtime: BlockRuntime,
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
	/// The holds registered, by id.
	holds: HashMap<u64, Hold>,
	/// The finalized blocks scanned under a hold, by number.
	scanned: BTreeMap<u64, Arc<ScannedBlock>>,
	/// The number of each scanned block, by hash.
	scanned_numbers: HashMap<H256, u64>,
}

impl Blocks {
	/// Starts a follow's record from `block`, the newest hash of its
	/// `initialized` event, which is both its finalized and its best block.
	pub fn initialized(&mut self, block: HashAndNumber, parent: H256, runtime: BlockRuntime) {
		self.pinned.clear();
		self.pinned.insert(
			block.hash,
			PinnedBlock { number: block.number, parent, runtime, leases: 0, released_at: None },
		);
		self.following = true;
		self.finalized = Some(block);
		self.best = Some(block);
		self.note_finalized(block);
		for hold in self.holds.values_mut().filter(|hold| hold.until.is_none()) {
			let opened_at =
				hold.opened_at.map_or(block.number, |opened_at| opened_at.min(block.number));
			hold.opened_at = Some(opened_at);
		}
	}

	/// Drops every pinned block, as when their follow ends.
	pub fn end_generation(&mut self) {
		self.pinned.clear();
		self.following = false;
	}

	/// Records a `newBlock`, numbered one past its parent and with its
	/// parent's runtime unless `announced` gives another. `None` when the
	/// record does not hold the parent.
	pub fn new_block(
		&mut self,
		hash: H256,
		parent: H256,
		announced: Option<BlockRuntime>,
	) -> Option<HashAndNumber> {
		let parent_block = self.pinned.get(&parent)?;
		let number = parent_block.number + 1;
		let runtime = announced.unwrap_or_else(|| parent_block.runtime.clone());
		self.pinned
			.insert(hash, PinnedBlock { number, parent, runtime, leases: 0, released_at: None });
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
			return Resolved::Wait;
		}
		let pinned = |head: Option<HashAndNumber>| {
			head.filter(|head| self.pinned.contains_key(&head.hash))
				.map_or(Resolved::Wait, Resolved::Pinned)
		};
		match at {
			At::Best => pinned(self.best),
			At::Finalized => pinned(self.finalized),
			At::Hash(hash) => match self.pinned_block(hash) {
				Some(block) => Resolved::Pinned(block),
				None if self.finalized_at_or_below_head(hash) => Resolved::Unknown,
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

	/// The runtime of the pinned block `hash`.
	pub fn runtime(&self, hash: H256) -> Option<&BlockRuntime> {
		self.pinned.get(&hash).map(|block| &block.runtime)
	}

	/// The spec version of the runtime of the pinned block `hash`, when the
	/// follow reported a readable one.
	pub fn spec_version(&self, hash: H256) -> Option<u32> {
		match self.runtime(hash)? {
			BlockRuntime::Valid { spec_version } => Some(*spec_version),
			BlockRuntime::Invalid(_) | BlockRuntime::Unknown => None,
		}
	}

	/// The parent of the pinned block `hash`.
	pub fn parent(&self, hash: H256) -> Option<H256> {
		self.pinned.get(&hash).map(|block| block.parent)
	}

	/// The finalized block at `number`, while the finalized list holds it.
	pub fn finalized_hash(&self, number: u64) -> Option<H256> {
		self.finalized_list.get(&number).copied()
	}

	/// The block at `number`: from the scan record, then the finalized list,
	/// else from the current follow's best chain walked back through its
	/// parents.
	pub fn at_height(&self, number: u64) -> AtHeight {
		let scanned = self.scanned.get(&number).map(|scanned| scanned.block.hash);
		if let Some(hash) = scanned.or_else(|| self.finalized_hash(number)) {
			return AtHeight::Block(hash);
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

	/// The number of the block `hash`, while the scan record holds it, the
	/// follow pins it or the finalized list holds it.
	pub fn number_of(&self, hash: H256) -> Option<u64> {
		let scanned = self.scanned_numbers.get(&hash).copied();
		scanned
			.or_else(|| self.pinned_block(hash).map(|block| block.number))
			.or_else(|| {
				self.finalized_list
					.iter()
					.find_map(|(number, listed)| (*listed == hash).then_some(*number))
			})
	}

	/// Registers the hold `id`, open from the current follow's finalized
	/// block, or from the next follow's first when none is live.
	pub fn hold(&mut self, id: u64) {
		self.holds.insert(id, Hold::open(self.following_finalized()));
	}

	/// Moves the floor of the hold `id` to `from` and its last block to
	/// `until`, as [`Hold::update`] does at the current follow's finalized
	/// block, then drops the scanned blocks no hold keeps.
	pub fn update_hold(&mut self, id: u64, from: Option<u64>, until: Option<u64>) {
		let newest = self.following_finalized();
		let Some(hold) = self.holds.get_mut(&id) else { return };
		hold.update(from, until, newest);
		self.drop_unheld();
	}

	/// Forgets the hold `id`, and the scanned blocks no other hold keeps.
	pub fn release_hold(&mut self, id: u64) {
		self.holds.remove(&id);
		self.drop_unheld();
	}

	/// Whether a hold has the finalized block at `number` scanned.
	pub fn holds_want(&self, number: u64) -> bool {
		self.holds.values().any(|hold| hold.wants(number))
	}

	/// Adds `block` to the scan record while a hold still wants it.
	pub fn record_scanned(&mut self, block: ScannedBlock) {
		let HashAndNumber { hash, number } = block.block;
		if !self.holds_want(number) {
			return;
		}
		if let Some(replaced) = self.scanned.insert(number, Arc::new(block)) {
			self.scanned_numbers.remove(&replaced.block.hash);
		}
		self.scanned_numbers.insert(hash, number);
	}

	/// What the hub read of the block `hash`, while the scan record holds it.
	pub fn scanned(&self, hash: H256) -> Option<Arc<ScannedBlock>> {
		self.scanned.get(self.scanned_numbers.get(&hash)?).cloned()
	}

	/// A block the current follow pins whose runtime has `spec_version`: the
	/// finalized or the best one when it does, since those stay pinned
	/// longest.
	pub fn pinned_with_spec_version(&self, spec_version: u32) -> Option<H256> {
		let runs = |block: &PinnedBlock| block.runtime == BlockRuntime::Valid { spec_version };
		let heads = [self.finalized, self.best].into_iter().flatten().map(|head| head.hash);
		let head = heads.into_iter().find(|hash| self.pinned.get(hash).is_some_and(runs));
		head.or_else(|| {
			self.pinned.iter().find_map(|(hash, block)| {
				(block.released_at.is_none() && runs(block)).then_some(*hash)
			})
		})
	}

	/// Drops every scanned block below the lowest floor of any hold, and all
	/// of them when no hold keeps any.
	fn drop_unheld(&mut self) {
		let Some(floor) = self.holds.values().filter_map(Hold::floor).min() else {
			self.scanned.clear();
			self.scanned_numbers.clear();
			return;
		};
		let kept = self.scanned.split_off(&floor);
		for dropped in mem::replace(&mut self.scanned, kept).into_values() {
			self.scanned_numbers.remove(&dropped.block.hash);
		}
	}

	/// Whether the finalized list holds `hash` at or below the current
	/// follow's finalized block.
	fn finalized_at_or_below_head(&self, hash: H256) -> bool {
		let Some(head) = self.finalized else { return false };
		self.finalized_list.range(..=head.number).any(|(_, listed)| *listed == hash)
	}

	/// The number of the current follow's finalized block.
	fn following_finalized(&self) -> Option<u64> {
		self.head(WatchedHead::Finalized).map(|finalized| finalized.number)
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

#[cfg(test)]
mod tests;
