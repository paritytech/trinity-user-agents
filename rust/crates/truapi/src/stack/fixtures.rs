//! Services the stack module's tests build.

use super::{HostChain, StackServices};

/// The services of a stack with these chains and HOP nodes.
pub fn services(chains: Vec<HostChain>, hop_nodes: Vec<&str>) -> StackServices {
	StackServices {
		chains,
		hop_nodes: hop_nodes.into_iter().map(str::to_owned).collect(),
		dub: "https://dub.test.invalid/".to_owned(),
		turn: "https://turn.test.invalid/".to_owned(),
		ipfs_gateway: "https://ipfs.test.invalid/ipfs/".to_owned(),
		dotns_content_resolver: [0xd2; 20],
		dotns_registry: None,
		account_data_store: None,
		coinage_instance: 3,
	}
}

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
