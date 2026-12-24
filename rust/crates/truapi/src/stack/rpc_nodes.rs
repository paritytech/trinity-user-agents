//! The RPC nodes a stack lists for its chains, for the core to dial before a
//! host has connected to any of them.

use std::collections::HashMap;

use truapi_provider::{
	ChainSource, EmbeddedChainProvider,
	platform::{ChainProvider, JsonRpcConnection},
};
use url::Url;

use super::HostChain;
use crate::platform::ProviderError;

/// Connects to each of a stack's chains over the RPC nodes the stack lists.
///
/// Dials a chain's next node when one cannot be reached.
pub struct RpcNodes {
	/// A chain's nodes in the order they are dialed, by genesis hash.
	by_genesis: HashMap<[u8; 32], Vec<Url>>,
}

impl RpcNodes {
	/// The nodes of `chains`, each chain's dialed from the one at `first`,
	/// counted around its list. A URL that does not parse is left out.
	pub fn starting_at(first: usize, chains: &[HostChain]) -> Self {
		let nodes = |chain: &HostChain| {
			let mut nodes: Vec<Url> =
				chain.rpc.iter().filter_map(|url| Url::parse(url).ok()).collect();
			let first = first.checked_rem(nodes.len()).unwrap_or_default();
			nodes.rotate_left(first);
			(chain.genesis_hash, nodes)
		};
		Self { by_genesis: chains.iter().map(nodes).collect() }
	}
}

#[async_trait::async_trait]
impl ChainProvider for RpcNodes {
	async fn connect(
		&self,
		genesis_hash: [u8; 32],
	) -> Result<Box<dyn JsonRpcConnection>, ProviderError> {
		let mut failure = ProviderError::UnknownGenesis { genesis: genesis_hash };
		for url in self.by_genesis.get(&genesis_hash).into_iter().flatten() {
			let node = EmbeddedChainProvider::builder()
				.chain(genesis_hash, ChainSource::rpc_node(url.clone()))
				.build();
			match node.connect(genesis_hash).await {
				Ok(connection) => return Ok(connection),
				Err(error) => {
					tracing::info!("a node of the stack cannot be reached: {error}");
					failure = error;
				},
			}
		}
		Err(failure)
	}
}
