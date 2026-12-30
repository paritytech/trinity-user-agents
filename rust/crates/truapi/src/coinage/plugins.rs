//! What the durability layer calls for the transactions of the layer: a submission policy,
//! which builds them, and a completion oracle, which proves what became of them.
//!
//! The core adds both with [`with_coinage`] when it creates the durability layer. The
//! coinage layer starts later, and nothing is built before it has shared its state through
//! [`SharedLayerState`].

mod layer_state;
mod oracle;
mod submission_policy;
mod wait_tag;

pub use layer_state::{LayerState, SharedLayerState};
pub use wait_tag::CoinageWaitTag;

use core::time::Duration;
use std::sync::Arc;

use self::{oracle::CoinageOracle, submission_policy::CoinageSubmissionPolicy};
use super::{
	assembly::Seed,
	chain::CoinageChainReader,
	registration::coinage_domain,
	tokens::{PersonhoodSource, UnloadQuotaTracker},
};
use crate::{
	Spawner, chain::ExtrinsicService, durable::DurableRegistry, platform::StackRun, store::Db,
};

/// How long a round of builds waits for everything that it reads about its unload tokens. An
/// unload cannot be built without the answer, so a slow connection has to be able to give it.
/// The other transactions of the round wait that long too.
const TOKEN_READ_LIMIT: Duration = Duration::from_secs(30);

/// What the plug-ins run on: only what exists before the layer starts.
pub struct CoinageDeps {
	/// The shared store.
	pub store: Db,
	/// The recovery phrase's entropy.
	pub seed: Arc<dyn Seed>,
	/// The current time, in Unix seconds.
	pub clock: Arc<dyn Fn() -> u64 + Send + Sync>,
	/// The People chain, which runs the coinage pallet.
	pub chain: CoinageChainReader,
	/// The run of the stack that the People chain belongs to.
	pub stack_run: StackRun,
	/// Builds extrinsics.
	pub extrinsics: Arc<ExtrinsicService>,
	/// The person whose free tokens pay for unloads.
	pub personhood: Arc<dyn PersonhoodSource>,
	/// Knows how many of these tokens are free. The running layer uses the same one.
	pub quota_tracker: Arc<UnloadQuotaTracker>,
	/// What the running layer shares with the plug-ins.
	pub layer_state: SharedLayerState,
	/// The address of the contract that lists the installations. When the stack
	/// names none, nothing waits for a registration.
	pub registry_contract: Option<[u8; 20]>,
	/// Runs the builds of a batch side by side.
	pub spawner: Spawner,
}

/// `registry` with the layer's domain on the People chain.
pub fn with_coinage(registry: DurableRegistry, deps: CoinageDeps) -> DurableRegistry {
	let deps = Arc::new(deps);
	let oracle = Arc::new(CoinageOracle::new(deps.clone()));
	let policy = Arc::new(CoinageSubmissionPolicy::new(deps.clone(), TOKEN_READ_LIMIT));
	registry.with_domain(coinage_domain(), deps.chain.genesis, oracle, policy)
}

#[cfg(test)]
mod tests;
