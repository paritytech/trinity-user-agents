//! [`BlockBackend`]: block data at any block the node still keeps.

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

/// What keeps a [`FinalizedHold`] registered with its backend. Dropping it
/// releases the hold.
pub trait HeldFinalized: Send + Sync {
	/// See [`FinalizedHold::update`].
	fn update(&self, from: Option<u64>, until: Option<u64>);
}

/// A standing request that a backend read every finalized block as its chain
/// reports it, so the block still answers once the node has let go of it.
/// Dropping the hold releases it, and with it what the backend read.
///
/// A new hold is open: the backend keeps blocks from the newest finalized
/// block it knows, or from the first it learns of when it knows none.
pub struct FinalizedHold(Option<Box<dyn HeldFinalized>>);

impl FinalizedHold {
	/// A hold on a backend that keeps nothing.
	pub fn none() -> Self {
		Self(None)
	}

	/// A hold that `held` keeps registered.
	pub fn new(held: impl HeldFinalized + 'static) -> Self {
		Self(Some(Box::new(held)))
	}

	/// Keeps blocks from `from` up, and stops reading past block `until`.
	///
	/// With no `until` the hold is open: the backend also keeps blocks from
	/// the finalized block it knew when the hold opened, and reads a bounded
	/// number of blocks past that one. With no `from` the holder needs no
	/// block beyond those.
	pub fn update(&self, from: Option<u64>, until: Option<u64>) {
		if let Some(held) = &self.0 {
			held.update(from, until);
		}
	}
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

	/// How the extrinsic with hash `extrinsic_hash` dispatched in block `at`,
	/// or `None` when the block does not contain it.
	async fn dispatch_outcome(
		&self,
		genesis: H256,
		at: HashAndNumber,
		extrinsic_hash: H256,
	) -> Result<Option<DispatchOutcome>, RuntimeFailure>;

	/// Asks the backend to read the finalized blocks of the chain with
	/// `genesis` as they are reported, until the hold is dropped. It returns
	/// once the hold is registered, without waiting for the chain. A backend
	/// that keeps nothing answers with a hold that does nothing.
	async fn hold_finalized(&self, _genesis: H256) -> Result<FinalizedHold, RuntimeFailure> {
		Ok(FinalizedHold::none())
	}
}
