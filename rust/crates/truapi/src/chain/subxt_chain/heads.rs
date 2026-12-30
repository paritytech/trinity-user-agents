//! [`ChainHeads`] for `ChainRuntime`.

use futures::stream::{self, BoxStream, StreamExt};
use subxt::utils::H256;

use crate::{
	chain::{ChainHeads, HashAndNumber, HeadEvent, Heads, WatchedHead},
	chain_runtime::{ChainRuntime, RuntimeFailure},
};

const HEADS: &str = "chain_heads";
const FINALIZED_BLOCK: &str = "chain_finalized_block";
const HEAD_EVENTS: &str = "chain_head_events";

#[async_trait::async_trait]
impl ChainHeads for ChainRuntime {
	async fn heads(&self, genesis: H256) -> Result<Heads, RuntimeFailure> {
		let hub = self.follow_hub(genesis).await?;
		hub.current().await.map_err(|error| error.into_failure(HEADS))
	}

	async fn finalized_block(&self, genesis: H256) -> Result<HashAndNumber, RuntimeFailure> {
		let hub = self.follow_hub(genesis).await?;
		hub.finalized().await.map_err(|error| error.into_failure(FINALIZED_BLOCK))
	}

	async fn head_events(
		&self,
		genesis: H256,
	) -> Result<BoxStream<'static, Result<HeadEvent, RuntimeFailure>>, RuntimeFailure> {
		let hub = self.follow_hub(genesis).await?;
		// A chain that cannot be reached fails the call.
		hub.finalized().await.map_err(|error| error.into_failure(HEAD_EVENTS))?;
		let finalized = hub.heads(WatchedHead::Finalized).map(HeadEvent::Finalized);
		let best = hub.heads(WatchedHead::Best).map(HeadEvent::Best);
		Ok(stream::select(finalized, best).map(Ok).boxed())
	}
}
