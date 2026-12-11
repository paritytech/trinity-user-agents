//! The chains of a stack as a host's own features keep them.

use trinity_stack::{Descriptor, known_stack};
use truapi::latest::ChainIdentifier;

use crate::chain_runtime::encode_hex;

/// The ids Parity's apps give the chains of the stacks they ship with, in
/// their chain config and in the payment records and other data they store.
/// These chains keep those ids, so that data stays theirs.
const KEPT_CHAIN_IDS: [KeptChainId; 12] = [
	KeptChainId::new("polkadot", ChainIdentifier::Relay, "release-relay"),
	KeptChainId::new("polkadot", ChainIdentifier::AssetHub, "release-ah"),
	KeptChainId::new("polkadot", ChainIdentifier::People, "release-people"),
	KeptChainId::new("polkadot", ChainIdentifier::Bulletin, "release-bulletin"),
	KeptChainId::new("paseo-next-v2", ChainIdentifier::Relay, "nightly-relay"),
	KeptChainId::new("paseo-next-v2", ChainIdentifier::AssetHub, "nightly-ah"),
	KeptChainId::new("paseo-next-v2", ChainIdentifier::People, "nightly-people"),
	KeptChainId::new("paseo-next-v2", ChainIdentifier::Bulletin, "nightly-bulletin"),
	KeptChainId::new("previewnet", ChainIdentifier::Relay, "preview-relay"),
	KeptChainId::new("previewnet", ChainIdentifier::AssetHub, "preview-ah"),
	KeptChainId::new("previewnet", ChainIdentifier::People, "preview-people"),
	KeptChainId::new("previewnet", ChainIdentifier::Bulletin, "preview-bulletin"),
];

/// The id one chain role of one known stack keeps.
struct KeptChainId {
	/// The stack's name in `known-stacks.json`.
	stack: &'static str,
	role: ChainIdentifier,
	chain_id: &'static str,
}

impl KeptChainId {
	const fn new(stack: &'static str, role: ChainIdentifier, chain_id: &'static str) -> Self {
		Self { stack, role, chain_id }
	}

	/// Whether this is the id of the chain with `role` of the stack `stack_id`.
	fn names(&self, stack_id: &str, role: &str) -> bool {
		<&str>::from(self.role) == role &&
			known_stack(self.stack)
				.expect("KEPT_CHAIN_IDS names only stacks in known-stacks.json")
				.stack_id() == stack_id
	}
}

/// A chain of the stack a host runs, as the host's own features keep it.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct HostChain {
	/// The chain's role in the descriptor, such as `People`.
	pub role: String,
	/// The id the host keeps the chain under, which its chain config also
	/// uses. A relay, Asset Hub, People or Bulletin chain of the known stacks
	/// `polkadot`, `paseo-next-v2` or `previewnet` has the id Parity's apps
	/// keep its data under, such as `release-people`. Any other chain's id is its stack's id
	/// and its role joined by `/`, such as `0x4d43…e239/Web3Storage`, so no
	/// two stacks share one.
	pub chain_id: String,
	/// The chain's genesis hash.
	pub genesis_hash: [u8; 32],
	/// The chain's WebSocket endpoints, most preferred first.
	pub rpc: Vec<String>,
	/// Keep data cached from the chain, such as its metadata and storage,
	/// under this key, and drop what is kept under another. It changes when
	/// the chain restarts from genesis or the stack starts a new
	/// `generation`, so data cached from a chain that is gone is never read
	/// as this chain's. Two stacks that share genesis hashes, such as a fork
	/// and its source, get different keys. Treat it as opaque.
	pub cache_key: String,
}

impl HostChain {
	/// The chains `descriptor` names, in its order, for the stack `stack_id`.
	pub fn of_stack(stack_id: &str, descriptor: &Descriptor) -> Vec<Self> {
		descriptor
			.chains
			.iter()
			.map(|chain| {
				let genesis_hash = chain.genesis();
				Self {
					role: chain.role.clone(),
					chain_id: chain_id(stack_id, &chain.role),
					genesis_hash,
					rpc: chain.rpc.clone(),
					cache_key: format!(
						"{stack_id}:{}:{}",
						descriptor.generation,
						encode_hex(&genesis_hash)
					),
				}
			})
			.collect()
	}
}

/// The id the host keeps the chain with `role` of the stack `stack_id` under.
fn chain_id(stack_id: &str, role: &str) -> String {
	match KEPT_CHAIN_IDS.iter().find(|kept| kept.names(stack_id, role)) {
		Some(kept) => kept.chain_id.to_owned(),
		None => format!("{stack_id}/{role}"),
	}
}

#[cfg(test)]
mod tests;
