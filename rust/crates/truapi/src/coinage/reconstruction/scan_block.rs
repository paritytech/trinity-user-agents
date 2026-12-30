//! The block that a scan reads: the finalized one of a node that is up to date.

use core::time::Duration;

use super::{ReconstructError, ReconstructionDeps};
use crate::{chain::HashAndNumber, coinage::ledger::highest_finalized_block};

/// How old the finalized block may be by the clock. Finality takes less than a minute, and the
/// rest is a margin that we chose for a slow chain and a clock that is a little wrong.
///
/// Right after a reinstall the store has seen no block yet. Only the age of the block shows then
/// that the node still syncs. A phone whose clock is far ahead does not recover until its clock is
/// right.
const MAX_BLOCK_AGE: Duration = Duration::from_secs(512);

impl ReconstructionDeps {
	/// The finalized block of the People chain at this moment. Fails while the node still syncs,
	/// because it shows newer coins as absent.
	///
	/// A best block would not do. A reorganisation can drop it, and a scan does not read a key
	/// again.
	pub async fn read_synced_finalized_block(&self) -> Result<HashAndNumber, ReconstructError> {
		let block = self.people.coinage.heads().await?.finalized;
		let highest_seen = self.store.read(highest_finalized_block).await?;
		if highest_seen.is_some_and(|seen| seen.is_ahead_of_node(block.number, &self.stack_run)) {
			return Err(ReconstructError::NodeBehind { finalized: block.number });
		}
		let block_time = self.people.coinage.time_at(block.hash).await?;
		check_block_is_recent(block_time, (self.clock)())?;
		Ok(block)
	}
}

/// Checks that a finalized block with the time `block_time` comes from a node that is up to date
/// at `now`. Both are in Unix seconds.
pub fn check_block_is_recent(block_time: u64, now: u64) -> Result<(), ReconstructError> {
	let age = Duration::from_secs(now.saturating_sub(block_time));
	if age > MAX_BLOCK_AGE {
		return Err(ReconstructError::BlockTooOld { age, limit: MAX_BLOCK_AGE });
	}
	Ok(())
}
