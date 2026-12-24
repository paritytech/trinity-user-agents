//! Chains the stack module's tests build.

use super::HostChain;

/// A stack chain with this role, id and genesis hash, served at
/// `wss://<chain_id>.test.invalid`, as the stack generation `cache_key` names it.
pub fn chain(role: &str, chain_id: &str, genesis_hash: [u8; 32], cache_key: &str) -> HostChain {
	HostChain {
		role: role.to_owned(),
		chain_id: chain_id.to_owned(),
		genesis_hash,
		rpc: vec![format!("wss://{chain_id}.test.invalid")],
		cache_key: cache_key.to_owned(),
	}
}
