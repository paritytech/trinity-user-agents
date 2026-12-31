//! Chains the stack module's tests build.

use std::collections::BTreeMap;

use super::{HeldAsset, HostChain, PaymentAsset, PaymentAssetIds, StackServices, Token};
use crate::{
	chain::Node,
	test_support::{ASSET_HUB_METADATA_BYTES, AssetMetadata, asset_metadata_key},
};

/// The genesis hash of [`nightly`]'s Asset Hub.
pub const ASSET_HUB: [u8; 32] = [0xcc; 32];

/// The genesis hash of [`nightly`]'s People chain.
pub const PEOPLE: [u8; 32] = [0xa1; 32];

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

/// A stack chain with this role and genesis hash, served at
/// `wss://<role>.test.invalid`, as the stack generation `cache_key` names it: a
/// stack id, a colon and the generation, or the generation alone.
pub fn chain(role: &str, genesis_hash: [u8; 32], cache_key: &str) -> HostChain {
	let (stack_id, _) = cache_key.split_once(':').unwrap_or_default();
	HostChain {
		stack_id: stack_id.to_owned(),
		role: role.to_owned(),
		genesis_hash,
		rpc: vec![format!("wss://{role}.test.invalid")],
		cache_key: cache_key.to_owned(),
	}
}

/// The nightly stack, paying in pUSD, whose chains run as `cache_key` names
/// them.
pub fn nightly(cache_key: &str) -> StackServices {
	let chains = vec![chain("AssetHub", ASSET_HUB, cache_key), chain("People", PEOPLE, cache_key)];
	StackServices { payment_asset: Some(nightly_pusd()), ..services(chains, Vec::new()) }
}

/// Paseo Next's pUSD, asset 50000413 of Asset Hub 1500's `Assets` pallet, as
/// the nightly build keeps it.
pub fn nightly_pusd() -> PaymentAsset {
	PaymentAsset {
		chain: "People".to_owned(),
		asset_id: 1,
		issuer_chain: "AssetHub".to_owned(),
		issuer_para_id: 1500,
		pallet: "Assets".to_owned(),
		id: 50_000_413,
	}
}

/// The ids the nightly build's config gives, with [`nightly_pusd`]'s on People.
pub fn nightly_payment_asset_ids() -> PaymentAssetIds {
	let PaymentAsset { chain, asset_id, .. } = nightly_pusd();
	PaymentAssetIds::try_new(BTreeMap::from([(chain, asset_id)]))
		.expect("pUSD is not kept under the native token's id")
}

/// What Asset Hub holds for [`nightly_pusd`] in `Assets.Metadata`.
pub fn pusd_metadata() -> AssetMetadata {
	AssetMetadata {
		deposit: 0,
		name: b"Digital Dollar".to_vec(),
		symbol: b"pUSD".to_vec(),
		decimals: 6,
		is_frozen: false,
	}
}

/// Makes `node` an Asset Hub that issues pUSD as asset `id` of its `Assets`
/// pallet, which has index 50.
pub fn issue_pusd(node: &mut Node, id: u32) {
	use parity_scale_codec::Encode;

	node.metadata = ASSET_HUB_METADATA_BYTES;
	node.store_at_every_block(asset_metadata_key(id), pusd_metadata().encode());
}

/// [`nightly_pusd`] as the host pays in it on People.
pub fn held_pusd() -> HeldAsset {
	HeldAsset {
		asset_id: 1,
		token: token("pUSD", 6),
		pallet: "Assets".to_owned(),
		key: "0x010300711704320576c8eb0b".to_owned(),
	}
}

/// The token with this symbol and these decimals.
pub fn token(symbol: &str, decimals: u8) -> Token {
	Token::try_new(symbol.to_owned(), decimals).expect("the test token is within a token's limits")
}
