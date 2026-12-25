//! [`Round`]: one set of reads at one best block, and the write that stores them.

use std::collections::HashMap;

use subxt::utils::H256;

use super::{ObserveError, ObserverDeps};
use crate::{
	chain::Heads,
	coinage::{
		Asset, ChainParams, Exponent, Snapshot,
		assembly::AssetKeys,
		asset_reader::{AssetReader, UnloadedCounts},
		ledger::{
			self, BlockReads, BlockRef, ReadOutcome, Subject, highest_finalized,
			record_final_claims, record_observations, set_import_output_exponent,
		},
	},
	store::DbError,
};

/// The state one round reads in.
///
/// The ledger is read before the heads. So the finalized block of the round is
/// never older than a final result that the ledger holds.
pub struct Round<'a> {
	/// What observation runs on.
	pub deps: &'a ObserverDeps,
	/// The position of this read among the others, see `ReadOrder`.
	pub position: u64,
	/// The ledger.
	pub view: Snapshot,
	/// The finalized block, and the best block that the round reads at.
	pub heads: Heads,
	/// Whether the node still syncs. Its reads count as failed then, and nothing
	/// may be concluded from them.
	pub is_node_behind: bool,
	/// The current time, in Unix seconds.
	pub now: u64,
	/// The parameters of the chain.
	pub params: &'a ChainParams,
}

/// What a round stores.
#[derive(Default)]
pub struct Findings {
	/// The values read at the best block.
	pub reads: Vec<(Subject, ReadOutcome)>,
	/// The handed-out coins whose claim became final.
	pub final_claims: Vec<Asset>,
	/// The outputs of claims that hold another denomination than the chain shows,
	/// with the right one.
	pub import_outputs: Vec<(Asset, Exponent)>,
}

impl<'a> Round<'a> {
	/// Reads the ledger and chooses the block of the read at `position`.
	pub async fn open(
		deps: &'a ObserverDeps,
		position: u64,
		now: u64,
		params: &'a ChainParams,
	) -> Result<Self, ObserveError> {
		let (view, highest_finalized) = read_ledger(deps).await?;
		let heads = deps.chain.heads().await.map_err(|_| ObserveError::Heads)?;
		let is_node_behind = ledger::is_node_behind(heads.best.number, highest_finalized);
		Ok(Self { deps, position, view, heads, is_node_behind, now, params })
	}

	/// What the best block shows for each of `assets`. An asset whose read failed is
	/// missing.
	pub async fn read_assets(
		&self,
		assets: &[Asset],
		keys: &AssetKeys,
	) -> HashMap<Asset, ReadOutcome> {
		self.reader(self.heads.best.hash, keys).read(assets).await
	}

	/// Reads assets at the block `at`.
	pub fn reader<'b>(&'b self, at: H256, keys: &'b AssetKeys) -> AssetReader<'b> {
		AssetReader {
			chain: &*self.deps.chain,
			members: &*self.deps.members,
			people_genesis: self.deps.people_genesis,
			at,
			keys,
			view: &self.view,
			params: self.params,
			unloaded_counts: UnloadedCounts::Read,
		}
	}

	/// Stores `findings` in one store transaction.
	pub async fn store(&self, findings: Findings) -> Result<(), ObserveError> {
		let Findings { reads, final_claims, import_outputs } = findings;
		let block_reads = self.block_reads(reads);
		let (now, page_size) = (self.now, self.params.config().ring_page_size);
		let write = self.deps.store.write(move |tx| {
			record_observations(tx, &block_reads, now, page_size)?;
			record_final_claims(tx, &final_claims, now)?;
			for (output, exponent) in &import_outputs {
				set_import_output_exponent(tx, *output, *exponent)?;
			}
			Ok(())
		});
		Ok(write.await?)
	}

	/// `reads` as made at the best block of the round.
	fn block_reads(&self, reads: Vec<(Subject, ReadOutcome)>) -> BlockReads {
		let Heads { finalized, best } = self.heads;
		let number = |block: u64| u32::try_from(block).unwrap_or(u32::MAX);
		BlockReads {
			at: BlockRef { number: number(best.number), hash: best.hash.0 },
			finalized: number(finalized.number),
			run: self.deps.stack_run.clone(),
			reads,
		}
	}
}

/// The ledger and the highest finalized block seen so far, in one state.
async fn read_ledger(deps: &ObserverDeps) -> Result<(Snapshot, u32), DbError> {
	let run = deps.stack_run.clone();
	let read = deps.store.read(move |conn| {
		let conn = conn.unchecked_transaction()?;
		Ok((ledger::snapshot(&conn)?, highest_finalized(&conn, &run)?))
	});
	read.await
}
