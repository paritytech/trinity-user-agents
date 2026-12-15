//! Services the stack module's tests build.

use super::{HostChain, KeptAsset, PaymentAsset, StackServices};

/// The services of a stack with these chains and HOP nodes, paying in no
/// asset.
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
		payment_asset: None,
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

/// Paseo Next's pUSD, asset 50000413 of Asset Hub 1500's `Assets` pallet, as
/// the nightly build keeps it.
pub fn nightly_pusd() -> PaymentAsset {
	PaymentAsset {
		paid: KeptAsset { chain_id: "nightly-people".to_owned(), asset_id: 1 },
		issued: KeptAsset { chain_id: "nightly-ah".to_owned(), asset_id: 3 },
		pallet: "Assets".to_owned(),
		id: 50_000_413,
		issuer_para_id: 1500,
	}
}
