//! [`ChainSpec`] for `ChainRuntime`.

use serde_json::Value;
use subxt::utils::H256;

use crate::{
	chain::ChainSpec,
	chain_runtime::{ChainRuntime, RuntimeFailure},
};

const PROPERTIES: &str = "chain_spec_properties";

#[async_trait::async_trait]
impl ChainSpec for ChainRuntime {
	async fn properties(&self, genesis: H256) -> Result<Value, RuntimeFailure> {
		self.spec_properties(PROPERTIES, genesis.as_bytes()).await
	}
}
