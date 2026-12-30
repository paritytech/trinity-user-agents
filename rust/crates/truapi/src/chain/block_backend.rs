//! [`BlockBackend`]: block data at any block the node still keeps.

use futures::stream::BoxStream;
use subxt::utils::H256;

use super::HashAndNumber;
use crate::chain_runtime::RuntimeFailure;

/// Whether an included extrinsic dispatched successfully.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchOutcome {
	/// `System.ExtrinsicSuccess` was emitted for it.
	Succeeded,
	/// `System.ExtrinsicFailed` was emitted for it, with this dispatch error
	/// as named by the metadata of the runtime that produced the block. An
	/// error that does not decode reads
	/// `undecodable dispatch error 0x<fields>: <cause>`, where `<fields>` is
	/// the hex of the event's encoded fields, the dispatch error first.
	Failed(String),
}

/// Block data at any block the node still keeps.
#[async_trait::async_trait]
pub trait BlockBackend: Send + Sync {
	/// Hash of the block at `number`, canonical up to the finalized height.
	/// Above it, a reorg can change the hash returned for the same height.
	async fn block_hash(&self, genesis: H256, number: u64) -> Result<Option<H256>, RuntimeFailure>;

	/// Number of the block with `hash`.
	async fn block_number(&self, genesis: H256, hash: H256) -> Result<Option<u64>, RuntimeFailure>;

	/// Hashes of the extrinsics in the block with hash `at`, in block order.
	async fn extrinsic_hashes(
		&self,
		genesis: H256,
		at: H256,
	) -> Result<Option<Vec<H256>>, RuntimeFailure>;

	/// Each block the chain finalizes from now on with the hashes of its
	/// extrinsics, read as the chain reports it. A block that cannot be read
	/// then is left out.
	fn finalized_bodies(&self, genesis: H256) -> BoxStream<'static, (HashAndNumber, Vec<H256>)>;

	/// How the extrinsic with hash `extrinsic_hash` dispatched in block `at`,
	/// or `None` when the block does not contain it.
	async fn dispatch_outcome(
		&self,
		genesis: H256,
		at: HashAndNumber,
		extrinsic_hash: H256,
	) -> Result<Option<DispatchOutcome>, RuntimeFailure>;
}
