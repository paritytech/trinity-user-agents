//! [`ProductDomains`]: the chains a product registers transactions on, one
//! durable domain each.

use std::sync::Arc;

use subxt::utils::H256;

use super::{policy::ProductCallPolicy, signer::ProductSigner};
use crate::{
	chain::ExtrinsicService,
	durable::{DomainId, DurableRegistry, Unobservable},
};

/// The chains a product registers transactions on: Asset Hub and People.
pub struct ProductDomains {
	/// Asset Hub's genesis hash.
	pub asset_hub: H256,
	/// People's genesis hash.
	pub people: H256,
}

impl ProductDomains {
	/// The domain of `genesis`, or `None` for a chain products register no
	/// transactions on.
	pub fn domain(&self, genesis: H256) -> Option<DomainId> {
		self.chains().contains(&genesis).then(|| product_domain(genesis))
	}

	fn chains(&self) -> [H256; 2] {
		[self.asset_hub, self.people]
	}
}

/// `registry` with a product domain on each chain of `domains`, whose
/// attempts `signer` signs and `extrinsics` builds.
pub fn with_product_transactions(
	registry: DurableRegistry,
	domains: &ProductDomains,
	signer: Arc<dyn ProductSigner>,
	extrinsics: Arc<ExtrinsicService>,
) -> DurableRegistry {
	domains.chains().into_iter().fold(registry, |registry, genesis| {
		let policy = ProductCallPolicy::new(genesis, signer.clone(), extrinsics.clone());
		registry.with_domain(
			product_domain(genesis),
			genesis,
			Arc::new(Unobservable),
			Arc::new(policy),
		)
	})
}

fn product_domain(genesis: H256) -> DomainId {
	DomainId::new(format!("product:{}", hex::encode(genesis.0)))
}
