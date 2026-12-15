//! [`ChainSpec`]: what a chain's spec says of it.

use serde_json::Value;
use subxt::utils::H256;

use crate::chain_runtime::RuntimeFailure;

/// What a chain's spec says of it, as the chain's node answers.
#[async_trait::async_trait]
pub trait ChainSpec: Send + Sync {
	/// The spec's `properties` object, which names the chain's token in
	/// `tokenSymbol` and `tokenDecimals`.
	async fn properties(&self, genesis: H256) -> Result<Value, RuntimeFailure>;
}
