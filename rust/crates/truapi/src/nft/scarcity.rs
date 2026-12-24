//! What the Scarcity pallet holds for each item key. Everything that knows
//! the pallet's storage layout stays in here.

mod chain;
mod holdings;
mod move_budget;
mod oracle;
mod policy;
#[cfg(test)]
mod testing;
mod tracker;
mod transfer;
mod transfer_params;

use std::sync::Arc;

use subxt::utils::H256;

pub use holdings::ScarcityHoldings;
pub use move_budget::{DestinationKind, MoveBudget, MoveBudgetSource, ScarcityMoveBudget};
pub use policy::TRANSFER_WAIT_LIMIT_SECS;
#[cfg(test)]
pub use testing::{ASSET_HUB_PIPELINE, FixedMoveBudget};
pub use tracker::{HoldingTracker, HoldingTrackerDeps};
pub use transfer_params::{
	InstanceRevision, SourceRevision, TransferMode, TransferParams, TransferSigner,
};

use self::{
	chain::ScarcityStorage,
	oracle::ScarcityTransferOracle,
	policy::{ScarcityTransferPolicy, ScarcityTransferPolicyDeps},
};
use super::{ImportedSecretStore, ItemSigner, operation::nft_domain};
use crate::{
	chain::{ChainHeads, ExtrinsicService, WatchedStorage},
	durable::DurableRegistry,
};

/// What NFT transfers need to be decided and built.
pub struct ScarcityTransfersDeps {
	/// Storage of the chain that runs the pallet.
	pub storage: Arc<dyn WatchedStorage>,
	/// Heads of that chain.
	pub heads: Arc<dyn ChainHeads>,
	/// Genesis of that chain.
	pub genesis: H256,
	/// Signs with the item keys the host derives.
	pub signer: Arc<dyn ItemSigner>,
	/// Holds the secrets of imported item keys.
	pub imported: ImportedSecretStore,
	/// Builds the transfers.
	pub extrinsics: Arc<ExtrinsicService>,
	/// The fee-less move budget a fee-less transfer is checked against.
	pub budget: Arc<dyn MoveBudgetSource>,
}

/// `registry` with the NFT domain on Asset Hub, whose transfers the Scarcity
/// oracle decides and the transfer policy builds.
pub fn with_scarcity_transfers(
	registry: DurableRegistry,
	deps: ScarcityTransfersDeps,
) -> DurableRegistry {
	let ScarcityTransfersDeps { storage, heads, genesis, signer, imported, extrinsics, budget } =
		deps;
	let chain = Arc::new(ScarcityStorage::new(storage, heads, genesis));
	let oracle = Arc::new(ScarcityTransferOracle::new(chain.clone()));
	let policy_deps =
		ScarcityTransferPolicyDeps { chain, signer, imported, extrinsics, genesis, budget };
	let policy = ScarcityTransferPolicy::new(policy_deps);
	registry.with_domain(nft_domain(), genesis, oracle, Arc::new(policy))
}
