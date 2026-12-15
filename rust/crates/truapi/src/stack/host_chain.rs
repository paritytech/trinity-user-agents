//! The chains of a stack as a host's own features keep them.

use std::collections::BTreeMap;

use trinity_stack::Descriptor;

use crate::chain_runtime::encode_hex;

/// A chain of the stack a host runs, as the host's own features keep it.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct HostChain {
	/// The chain's role in the descriptor, such as `People`.
	pub role: String,
	/// The id the host and its chain config keep the chain under. It is the id
	/// the build config's `chainIds` gives the chain's role, such as
	/// `release-people`, or else `<stack id>/<role>`.
	pub chain_id: String,
	/// The chain's genesis hash.
	pub genesis_hash: [u8; 32],
	/// The chain's WebSocket endpoints, most preferred first.
	pub rpc: Vec<String>,
	/// Keep data cached from the chain, such as metadata and storage, under
	/// this key and drop data kept under any other. It changes when the chain
	/// restarts from genesis or the stack starts a new `generation`, and
	/// differs between a fork and its source. Treat it as opaque.
	pub cache_key: String,
}

impl HostChain {
	/// The chains `descriptor` names, in its order, for the stack `stack_id`,
	/// with the ids `chain_ids` gives by role.
	pub fn of_stack(
		stack_id: &str,
		descriptor: &Descriptor,
		chain_ids: &BTreeMap<String, String>,
	) -> Vec<Self> {
		descriptor
			.chains
			.iter()
			.map(|chain| {
				let genesis_hash = chain.genesis();
				Self {
					role: chain.role.clone(),
					chain_id: chain_ids
						.get(&chain.role)
						.cloned()
						.unwrap_or_else(|| format!("{stack_id}/{}", chain.role)),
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

#[cfg(test)]
mod tests;
