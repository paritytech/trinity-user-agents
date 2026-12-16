//! [`ScarcityTransferOracle`]: proves an NFT transfer landed when its destination
//! holds the instance at the revision the transfer leaves it at.

use std::{
	collections::{HashMap, HashSet},
	sync::Arc,
};

use super::{
	chain::{ScarcityChain, ScarcityNft},
	transfer_params::{InstanceRevision, TransferMode, TransferParams},
};
use crate::{
	chain::{HashAndNumber, Heads, StorageWatchError},
	chain_runtime::RuntimeFailure,
	durable::{CompletionOracle, DurableTxEntry, DurableTxId, HeadKind, PassScope},
	nft::ItemKey,
};

const OPEN_PASS: &str = "scarcity_transfer_oracle";

/// Decides NFT transfers from what their destinations hold. A transfer is
/// built against revision N of its instance, and only the key holding it at
/// N, or the collection owner, can move it at N. A transfer that lands,
/// fee-less or paid, leaves the instance at its destination at revision
/// N + 1, and a failed dispatch leaves it at the source. So the destination
/// holding the instance at N + 1 means this transfer landed, whatever the
/// destination held before. The owner's `force_transfer` into the same
/// destination at N + 1 looks the same, which needs the owner to target a
/// fresh key of ours. Any other revision proves nothing, since the instance
/// may have landed and moved on: the engine's block search decides.
///
/// A fee-less transfer is valid only while its instance stands at N. Once
/// the instance stands past N at the finalized head, no later block can
/// include the transfer, and the block search up to that head decides
/// whether it landed. A paid transfer signs no revision, so the oracle
/// proves nothing about which later blocks can include it.
pub struct ScarcityTransferOracle {
	chain: Arc<dyn ScarcityChain>,
}

impl ScarcityTransferOracle {
	/// An oracle reading `chain`.
	pub fn new(chain: Arc<dyn ScarcityChain>) -> Self {
		Self { chain }
	}

	/// The fee-less transfers of `transfers` whose instance stands past the
	/// revision they signed at `at`.
	async fn stale_at(
		&self,
		transfers: &[BuiltTransfer],
		at: HashAndNumber,
	) -> Result<HashSet<DurableTxId>, RuntimeFailure> {
		let fee_less: Vec<&BuiltTransfer> = transfers
			.iter()
			.filter(|transfer| transfer.mode == TransferMode::FeeLess)
			.collect();
		let instances: Vec<u64> =
			fee_less.iter().map(|transfer| transfer.built_at.instance).collect();
		let now = self.chain.instances_at(at.hash, &instances).await.map_err(runtime_failure)?;
		Ok(fee_less
			.into_iter()
			.zip(now)
			.filter(|(transfer, now)| transfer.built_at.is_passed_by(*now))
			.map(|(transfer, _)| transfer.id)
			.collect())
	}

	/// Whether each of `transfers` landed by `at`.
	async fn landed_at(
		&self,
		transfers: &[BuiltTransfer],
		at: HashAndNumber,
	) -> Result<HashMap<DurableTxId, bool>, RuntimeFailure> {
		let destinations: Vec<ItemKey> =
			transfers.iter().map(|transfer| transfer.destination).collect();
		let held = self.chain.nfts_at(at.hash, &destinations).await.map_err(runtime_failure)?;
		Ok(transfers
			.iter()
			.zip(held)
			.map(|(transfer, held)| (transfer.id, transfer.left_as(held)))
			.collect())
	}
}

#[async_trait::async_trait]
impl CompletionOracle for ScarcityTransferOracle {
	async fn open_pass(
		&self,
		transactions: &[DurableTxEntry],
		heads: &Heads,
	) -> Result<Box<dyn PassScope>, RuntimeFailure> {
		let transfers: Vec<_> = transactions.iter().filter_map(BuiltTransfer::of).collect();
		let (at_finalized, at_best, stale) = futures::future::try_join3(
			self.landed_at(&transfers, heads.finalized),
			self.landed_at(&transfers, heads.best),
			self.stale_at(&transfers, heads.finalized),
		)
		.await?;
		Ok(Box::new(TransferProofs { at_finalized, at_best, stale_at_finalized: stale }))
	}
}

/// A transfer with a live attempt, and the revision that attempt was built at.
struct BuiltTransfer {
	id: DurableTxId,
	destination: ItemKey,
	built_at: InstanceRevision,
	mode: TransferMode,
}

impl BuiltTransfer {
	/// The transfer `entry` makes, once an attempt of it was built.
	fn of(entry: &DurableTxEntry) -> Option<Self> {
		let plan = entry.plan.as_ref()?;
		let params = TransferParams::try_from(&plan.params).ok()?;
		let built_at = params.source_revision.built()?;
		Some(Self { id: entry.id, destination: params.destination, built_at, mode: params.mode })
	}

	/// Whether `held`, what the destination holds, is the instance as this
	/// transfer leaves it: one revision on.
	fn left_as(&self, held: Option<ScarcityNft>) -> bool {
		let next_revision = self.built_at.state_nonce.checked_add(1);
		held.is_some_and(|nft| {
			nft.instance == self.built_at.instance && Some(nft.state_nonce) == next_revision
		})
	}
}

/// Which transfers landed at each head of one pass, and which no block after
/// the finalized head can include.
struct TransferProofs {
	at_finalized: HashMap<DurableTxId, bool>,
	at_best: HashMap<DurableTxId, bool>,
	stale_at_finalized: HashSet<DurableTxId>,
}

impl PassScope for TransferProofs {
	fn proven_completed(&self, tx: &DurableTxEntry, head: HeadKind) -> bool {
		let landed = match head {
			HeadKind::Finalized => &self.at_finalized,
			HeadKind::Best => &self.at_best,
		};
		landed.get(&tx.id).copied().unwrap_or(false)
	}

	fn proven_unincludable(&self, tx: &DurableTxEntry, head: HeadKind) -> bool {
		match head {
			HeadKind::Finalized => self.stale_at_finalized.contains(&tx.id),
			HeadKind::Best => false,
		}
	}
}

fn runtime_failure(error: StorageWatchError) -> RuntimeFailure {
	match error {
		StorageWatchError::Chain(failure) => failure,
		other => RuntimeFailure::host_failure(OPEN_PASS, other.to_string()),
	}
}

#[cfg(test)]
mod tests;
