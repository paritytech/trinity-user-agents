//! C2 · Durability plug-ins: the layer's domain, and its completion oracle and
//! rebuild policy.
//!
//! The core adds the domain through [`with_coinage`] when it creates the
//! durability layer, which is before this layer starts. Building waits
//! behind [`Running`], which G3 opens at the end of its start sequence
//! (invariant 6). The oracle claims *not completed* only on facts that
//! cannot reverse, and only when no failed dispatch shows (invariants 2 and
//! 3).

mod oracle;
mod policy;
mod running;
mod wait_tag;

pub use running::{Running, RunningState};
pub use wait_tag::CoinageWaitTag;

use std::sync::{Arc, Weak};

use subxt::utils::H256;
use zeroize::Zeroizing;

use self::{oracle::CoinageOracle, policy::CoinagePolicy};
use super::{
	chain::{CoinageChain, recycler_collection},
	registration::coinage_domain,
};
use crate::{
	Spawner,
	chain::ExtrinsicService,
	durable::DurableRegistry,
	platform::StackRun,
	runtime::{
		membership::{MembersReader, RingCollectionId},
		personhood::PersonhoodProver,
	},
	store::Db,
};

/// The recovery phrase's entropy, which derives every key the layer uses.
pub trait Seed: Send + Sync {
	/// The entropy, or none while it is unavailable. It is wiped from memory when
	/// it is dropped.
	fn entropy(&self) -> Option<Zeroizing<Vec<u8>>>;
}

/// The person whose free tokens pay for unloads.
#[async_trait::async_trait]
pub trait PersonhoodSource: Send + Sync {
	/// A prover over the person's keys, or none while they are unavailable.
	async fn prover(&self) -> Option<PersonhoodProver<'static>>;
}

impl<Source: Seed> Seed for Weak<Source> {
	fn entropy(&self) -> Option<Zeroizing<Vec<u8>>> {
		self.upgrade()?.entropy()
	}
}

#[async_trait::async_trait]
impl<Source: PersonhoodSource> PersonhoodSource for Weak<Source> {
	async fn prover(&self) -> Option<PersonhoodProver<'static>> {
		self.upgrade()?.prover().await
	}
}

/// What the plug-ins run on: only what exists before the layer starts.
pub struct CoinageDeps {
	/// The shared store.
	pub store: Db,
	/// The recovery phrase's entropy.
	pub seed: Arc<dyn Seed>,
	/// The current time, in Unix seconds.
	pub clock: Arc<dyn Fn() -> u64 + Send + Sync>,
	/// Reads of the coinage pallet, which the People chain runs.
	pub people: Arc<dyn CoinageChain>,
	/// Reads of the members pallet of the People chain, which holds the recycler
	/// rings.
	pub members: Arc<dyn MembersReader>,
	/// The coinage instance the layer serves.
	pub instance: u32,
	/// The People chain's genesis.
	pub people_genesis: H256,
	/// The run of the stack that the People chain belongs to.
	pub stack_run: StackRun,
	/// Builds extrinsics.
	pub extrinsics: Arc<ExtrinsicService>,
	/// The person whose free tokens pay for unloads.
	pub personhood: Arc<dyn PersonhoodSource>,
	/// The handle G1 and G3 share with the plug-ins.
	pub running: Running,
	/// The address of the contract that lists the installations. When the stack
	/// names none, nothing waits for a registration.
	pub contract: Option<[u8; 20]>,
	/// Runs the builds of a batch side by side.
	pub spawner: Spawner,
}

impl CoinageDeps {
	/// The collection of the recycler rings of `exponent`.
	fn recycler_collection(&self, exponent: i8) -> RingCollectionId {
		recycler_collection(self.instance, exponent)
	}
}

/// `list` with the layer's domain on the People chain.
pub fn with_coinage(list: DurableRegistry, deps: CoinageDeps) -> DurableRegistry {
	let shared = Arc::new(deps);
	let oracle = Arc::new(CoinageOracle::new(shared.clone()));
	let policy = Arc::new(CoinagePolicy::new(shared.clone()));
	list.with_domain(coinage_domain(), shared.people_genesis, oracle, policy)
}

#[cfg(test)]
mod tests;
