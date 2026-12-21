//! [`PinnedChain`]: the [`PinnedView`] a recovery pass reads a chain through.

use std::collections::{BTreeMap, HashMap};

use futures::{StreamExt, stream};
use parking_lot::Mutex;
use subxt::utils::H256;

use super::ladder::{PinnedView, SearchResult};
use crate::{
	chain::{BlockBackend, ChainHeads, HashAndNumber, Heads},
	chain_runtime::RuntimeFailure,
};

/// Blocks read at once while searching a range.
const SEARCH_CONCURRENCY: usize = 16;

/// Finalized blocks kept per chain by [`Scanned`].
const SCANNED_BLOCKS: usize = 512;

/// The extrinsic hashes of finalized blocks, by chain and height, kept as
/// each chain reported them.
#[derive(Default)]
pub struct Scanned(Mutex<HashMap<H256, BTreeMap<u64, Body>>>);

/// A block's hash and the hashes of its extrinsics.
type Body = (H256, Vec<H256>);

impl Scanned {
	/// Keeps the `body` of finalized `block`, forgetting the oldest block
	/// past [`SCANNED_BLOCKS`].
	pub fn record(&self, genesis: H256, block: HashAndNumber, body: Vec<H256>) {
		let mut chains = self.0.lock();
		let blocks = chains.entry(genesis).or_default();
		blocks.insert(block.number, (block.hash, body));
		if blocks.len() > SCANNED_BLOCKS {
			blocks.pop_first();
		}
	}

	fn block(&self, genesis: H256, number: u64) -> Option<(HashAndNumber, Vec<H256>)> {
		let (hash, body) = self.0.lock().get(&genesis)?.get(&number)?.clone();
		Some((HashAndNumber { hash, number }, body))
	}
}

/// One chain's heads, read once, with its block data behind them.
pub struct PinnedChain<'a> {
	genesis: H256,
	heads: Heads,
	blocks: &'a dyn BlockBackend,
	scanned: &'a Scanned,
}

impl<'a> PinnedChain<'a> {
	/// Reads the heads of the chain with `genesis` and pins them.
	pub async fn pin(
		heads: &dyn ChainHeads,
		blocks: &'a dyn BlockBackend,
		scanned: &'a Scanned,
		genesis: H256,
	) -> Result<Self, RuntimeFailure> {
		Ok(Self { genesis, heads: heads.heads(genesis).await?, blocks, scanned })
	}
}

#[async_trait::async_trait]
impl PinnedView for PinnedChain<'_> {
	fn heads(&self) -> Heads {
		self.heads
	}

	async fn search(&self, from: u64, to: u64, tx_hash: H256) -> SearchResult {
		search_range(self.blocks, self.scanned, self.genesis, from, to, tx_hash).await
	}
}

/// Looks for `tx_hash` in the canonical blocks `from..=to`, reading hashes and
/// bodies concurrently. An unreadable block only ends the unbroken read that
/// absence is proven over: the search goes on, because a hit is evidence
/// whatever was skipped.
async fn search_range(
	blocks: &dyn BlockBackend,
	scanned: &Scanned,
	genesis: H256,
	from: u64,
	to: u64,
	tx_hash: H256,
) -> SearchResult {
	let mut bodies = stream::iter(from..=to)
		.map(|number| read_body(blocks, scanned, genesis, number))
		.buffered(SEARCH_CONCURRENCY);

	let mut read_advanced_to = None;
	let mut unbroken = true;
	while let Some(read) = bodies.next().await {
		let Some((block, body)) = read else {
			unbroken = false;
			continue;
		};
		if body.contains(&tx_hash) {
			let outcome = blocks.dispatch_outcome(genesis, block, tx_hash).await.ok().flatten();
			return SearchResult::Found { block, outcome };
		}
		if unbroken {
			read_advanced_to = Some(block.number);
		}
	}
	SearchResult::NotFound { read_advanced_to }
}

/// The canonical block at `number` and the extrinsic hashes in it, from the
/// scan when it read the block and else from the node, or `None` when either
/// cannot be read.
async fn read_body(
	blocks: &dyn BlockBackend,
	scanned: &Scanned,
	genesis: H256,
	number: u64,
) -> Option<(HashAndNumber, Vec<H256>)> {
	if let Some(read) = scanned.block(genesis, number) {
		return Some(read);
	}
	let hash = blocks.block_hash(genesis, number).await.ok().flatten()?;
	let body = blocks.extrinsic_hashes(genesis, hash).await.ok().flatten()?;
	Some((HashAndNumber { hash, number }, body))
}

#[cfg(test)]
mod tests;
