//! [`RecentBlocks`]: facts about the last blocks that a connection read at.

use std::collections::VecDeque;

use parking_lot::Mutex;

/// How many blocks are remembered. The core reads at the current heads, so an older
/// block is rarely asked for again.
const REMEMBERED_BLOCKS: usize = 16;

/// One fact about each of the last blocks. It must never change for a block, like its
/// number. Many reads at one block then ask the node for it once.
pub struct RecentBlocks<Block, Fact> {
	/// The block that was added last is at the end.
	facts: Mutex<VecDeque<(Block, Fact)>>,
}

impl<Block, Fact> Default for RecentBlocks<Block, Fact> {
	fn default() -> Self {
		Self { facts: Mutex::default() }
	}
}

impl<Block: Copy + PartialEq, Fact: Clone> RecentBlocks<Block, Fact> {
	/// The fact about `block`, unless it is not remembered.
	pub fn get(&self, block: Block) -> Option<Fact> {
		let facts = self.facts.lock();
		facts.iter().find(|(known, _)| *known == block).map(|(_, fact)| fact.clone())
	}

	/// Remembers `fact` about `block`, and forgets the oldest block when there are too
	/// many.
	pub fn insert(&self, block: Block, fact: Fact) {
		let mut facts = self.facts.lock();
		if facts.iter().any(|(known, _)| *known == block) {
			return;
		}
		if facts.len() == REMEMBERED_BLOCKS {
			facts.pop_front();
		}
		facts.push_back((block, fact));
	}
}
