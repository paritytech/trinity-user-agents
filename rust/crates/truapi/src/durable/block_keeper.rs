//! [`BlockKeeper`]: the engine's holds on finalized blocks, at most one per
//! chain.
//!
//! A hold has the chain's backend read each finalized block as it is
//! reported, so a recovery pass can still search a block the node has let go
//! of. A chain is held while a domain on it builds, since the birth block of
//! what it builds is not in the ledger yet, and while a row on it awaits a
//! verdict inside its window.
//!
//! Every change goes through one async lock and works from the committed
//! ledger read under it, so no change acts on rows older than the last one
//! did.

use std::{
	collections::{HashMap, HashSet},
	sync::Arc,
};

use futures::{StreamExt, channel::mpsc};
use subxt::utils::H256;
use tracing::warn;

use super::{dao, model::AwaitingWindow, oracle::DurableRegistry};
use crate::{
	chain::{BlockBackend, FinalizedHold},
	store::Db,
};

/// Owns the hold of every chain the engine needs finalized blocks of.
pub struct BlockKeeper {
	db: Db,
	registry: Arc<DurableRegistry>,
	blocks: Arc<dyn BlockBackend>,
	chains: futures::lock::Mutex<HashMap<H256, ChainHold>>,
	/// Tells [`Self::run`] the chain of each guard dropped.
	guard_drops: mpsc::UnboundedSender<H256>,
}

/// What the keeper holds of one chain.
#[derive(Default)]
struct ChainHold {
	/// `None` until the backend registers it.
	hold: Option<FinalizedHold>,
	/// How many domains on the chain are building.
	guards: usize,
	/// What the hold was last told to keep. A new hold is open with no floor
	/// of the keeper's.
	range: HoldRange,
}

/// The blocks a hold is told to keep: from the lowest block a row still has
/// to search, and up to the highest death, or open while a domain builds.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct HoldRange {
	from: Option<u64>,
	until: Option<u64>,
}

/// The blocks the awaiting rows of one chain still need.
#[derive(Clone, Copy)]
struct Needed {
	from: u64,
	until: u64,
}

/// Keeps a chain held open while a domain on it builds. Dropping it lets the
/// keeper close the hold over the rows the build committed.
pub struct BuildGuard {
	genesis: H256,
	guard_drops: mpsc::UnboundedSender<H256>,
}

impl Drop for BuildGuard {
	fn drop(&mut self) {
		// A keeper that is gone holds nothing to close.
		let _ = self.guard_drops.unbounded_send(self.genesis);
	}
}

impl BlockKeeper {
	/// A keeper over the ledger in `db`, holding blocks on `blocks`, and the
	/// stream of dropped guards its [`Self::run`] takes.
	pub fn new(
		db: Db,
		registry: Arc<DurableRegistry>,
		blocks: Arc<dyn BlockBackend>,
	) -> (Arc<Self>, mpsc::UnboundedReceiver<H256>) {
		let (guard_drops, dropped) = mpsc::unbounded();
		let chains = futures::lock::Mutex::new(HashMap::new());
		(Arc::new(Self { db, registry, blocks, chains, guard_drops }), dropped)
	}

	/// Holds the chain with `genesis` open until the guard is dropped, so
	/// every block finalized from now on is kept, whatever birth block the
	/// build picks. Take it before the build reads the chain, and drop it
	/// once every row it built is committed.
	pub async fn guard(&self, genesis: H256) -> BuildGuard {
		let mut chains = self.chains.lock().await;
		let chain = chains.entry(genesis).or_default();
		chain.guards += 1;
		// Made before the next wait, so a caller that leaves during it still
		// counts its guard out.
		let guard = BuildGuard { genesis, guard_drops: self.guard_drops.clone() };
		let open = HoldRange { from: chain.range.from, until: None };
		self.keep(genesis, chain, open).await;
		guard
	}

	/// Keeps every chain's hold to what the ledger and the guards need, on
	/// each commit that changes an awaiting row and on each guard dropped,
	/// for as long as it is polled.
	pub async fn run(self: Arc<Self>, dropped: mpsc::UnboundedReceiver<H256>) {
		let mut changes = dao::observe_awaiting_windows(&self.db).fuse();
		let mut dropped = dropped.fuse();
		loop {
			futures::select! {
				change = changes.select_next_some() => match change {
					// What was read is only a signal: the rows are read
					// again under the lock.
					Ok(_) => self.recompute(None).await,
					Err(error) => warn!(%error, "durable awaiting rows could not be observed"),
				},
				genesis = dropped.select_next_some() => self.recompute(Some(genesis)).await,
				complete => return,
			}
		}
	}

	/// Counts the guard of `dropped_guard` out, then gives each chain the
	/// hold its guards and its awaiting rows need, and drops the hold of a
	/// chain with neither. A ledger that cannot be read leaves every hold as
	/// it is.
	async fn recompute(&self, dropped_guard: Option<H256>) {
		let mut chains = self.chains.lock().await;
		if let Some(chain) = dropped_guard.and_then(|genesis| chains.get_mut(&genesis)) {
			chain.guards = chain.guards.saturating_sub(1);
		}
		let windows = match self.db.read(dao::awaiting_windows).await {
			Ok(windows) => windows,
			Err(error) => return warn!(%error, "durable awaiting rows could not be read"),
		};
		let needed = self.needed_by_chain(&windows);
		chains.retain(|genesis, chain| chain.guards > 0 || needed.contains_key(genesis));
		let held: HashSet<H256> = chains.keys().chain(needed.keys()).copied().collect();
		for genesis in held {
			let chain = chains.entry(genesis).or_default();
			let rows = needed.get(&genesis);
			let range = HoldRange {
				from: rows.map(|rows| rows.from),
				until: rows.filter(|_| chain.guards == 0).map(|rows| rows.until),
			};
			self.keep(genesis, chain, range).await;
		}
	}

	/// The blocks the rows of `windows` still need, by the chain of their
	/// domain. A row of a domain that is not registered needs none, since no
	/// pass decides it.
	fn needed_by_chain(&self, windows: &[AwaitingWindow]) -> HashMap<H256, Needed> {
		let mut needed: HashMap<H256, Needed> = HashMap::new();
		for row in windows {
			let Some(genesis) = self.registry.chain(&row.domain) else { continue };
			let (from, until) = (row.next_unread(), row.window.death());
			needed
				.entry(genesis)
				.and_modify(|chain| {
					chain.from = chain.from.min(from);
					chain.until = chain.until.max(until);
				})
				.or_insert(Needed { from, until });
		}
		needed
	}

	/// Registers the hold of `chain` if it has none, and tells it `range`
	/// unless that is what it keeps already. A hold the backend cannot
	/// register is asked for again on the next change.
	async fn keep(&self, genesis: H256, chain: &mut ChainHold, range: HoldRange) {
		if chain.hold.is_none() {
			match self.blocks.hold_finalized(genesis).await {
				Ok(hold) => {
					chain.hold = Some(hold);
					chain.range = HoldRange::default();
				},
				Err(error) => {
					return warn!(?genesis, %error, "durable blocks of a chain could not be held");
				},
			}
		}
		if let Some(hold) = &chain.hold &&
			chain.range != range
		{
			hold.update(range.from, range.until);
			chain.range = range;
		}
	}
}

#[cfg(test)]
mod tests;
