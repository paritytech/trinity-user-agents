//! The chains of a stack as a host's own features keep them.

use std::collections::BTreeMap;

use trinity_stack::Descriptor;

use crate::chain_runtime::encode_hex;

/// A chain of the stack a host runs, as the host's own features keep it.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct HostChain {
	/// The chain's role in the descriptor, such as `People`. No other chain of
	/// the stack has it, so a host keeps the chain under it in its stored data.
	pub role: String,
	/// The chain's genesis hash.
	pub genesis_hash: [u8; 32],
	/// The chain's WebSocket endpoints, most preferred first. Start at a random
	/// one, so the apps on a stack spread over them.
	pub rpc: Vec<String>,
	/// Keep data cached from the chain, such as metadata and storage, under
	/// this key and drop data kept under any other. It changes when the chain
	/// restarts from genesis or the stack starts a new `generation`, and
	/// differs between a fork and its source. Treat it as opaque.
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

	/// Whether this is a chain of the stack `stack_id`, which its
	/// [`Self::cache_key`] starts with.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn is_of_stack(&self, stack_id: &str) -> bool {
		self.cache_key.strip_prefix(stack_id).is_some_and(|rest| rest.starts_with(':'))
	}

	/// Whether a host that launched with `launched` can keep it while this is
	/// how the stack names the chain: it did not restart, and the stack still
	/// lists one of the endpoints the host launched with.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn still_serves(&self, launched: &Self) -> bool {
		self.role == launched.role &&
			self.cache_key == launched.cache_key &&
			self.rpc.iter().any(|endpoint| launched.rpc.contains(endpoint))
	}
}

/// What a host drops from the data it cached from a stack's chains, and what
/// it stores to compare with next time.
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct StaleChainCaches {
	/// The roles of the chains whose cached data, such as metadata and storage,
	/// the host drops.
	pub roles: Vec<String>,
	/// What the host stores once it dropped that data, and passes back as
	/// `record` next time. Treat it as opaque. `None` when nothing changed,
	/// so the host stores nothing.
	pub record: Option<String>,
}

/// The chains among `chains` whose cached data a host drops, given `record`,
/// the record it stored after its last drop.
///
/// A chain whose [`HostChain::cache_key`] differs from the recorded one is
/// stale, and so is a chain the record has no key for, since its role may have
/// named another chain before. An unreadable record counts as none. Empty
/// `chains` forget every key, so each chain listed later counts as stale.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn stale_chain_caches(chains: Vec<HostChain>, record: Option<String>) -> StaleChainCaches {
	let recorded: BTreeMap<String, String> =
		record.and_then(|record| serde_json::from_str(&record).ok()).unwrap_or_default();
	let current: BTreeMap<String, String> =
		chains.into_iter().map(|chain| (chain.role, chain.cache_key)).collect();
	if current == recorded {
		return StaleChainCaches { roles: Vec::new(), record: None };
	}
	let roles: Vec<String> = current
		.iter()
		.filter(|(role, cache_key)| recorded.get(*role) != Some(*cache_key))
		.map(|(role, _)| role.clone())
		.collect();
	let record = serde_json::to_string(&current).expect("a map of strings serializes; qed");
	StaleChainCaches { roles, record: Some(record) }
}

#[cfg(test)]
mod tests;
