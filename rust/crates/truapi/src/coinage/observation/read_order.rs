//! [`ReadOrder`]: which of two overlapping reads of a subject is newer.

use std::collections::HashMap;

use crate::coinage::ledger::{ReadOutcome, Subject};

/// Keeps the reads that overlap in the order in which they chose their blocks.
///
/// An import reads its coins while a round may still run at an older block. What the
/// import stored must not be replaced by what the round read before.
#[derive(Default)]
pub struct ReadOrder {
	/// How many reads have chosen their block.
	opened: u64,
	/// The position of the read that stored each subject last.
	stored_by: HashMap<Subject, u64>,
}

impl ReadOrder {
	/// The position of a read that chooses its block now, after every earlier one.
	pub fn open_next(&mut self) -> u64 {
		self.opened += 1;
		self.opened
	}

	/// The part of `reads` that no read after `position` has stored already.
	pub fn drop_outdated(
		&self,
		position: u64,
		mut reads: Vec<(Subject, ReadOutcome)>,
	) -> Vec<(Subject, ReadOutcome)> {
		reads.retain(|(subject, _)| {
			let last = self.stored_by.get(subject);
			last.is_none_or(|last| *last <= position)
		});
		reads
	}

	/// Remembers that the read at `position` stored `subjects`.
	pub fn record_stored(&mut self, position: u64, subjects: impl IntoIterator<Item = Subject>) {
		self.stored_by.extend(subjects.into_iter().map(|subject| (subject, position)));
	}
}
