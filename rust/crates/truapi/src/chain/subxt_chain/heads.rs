//! [`ChainHeads`] for `ChainRuntime`, read from the chain's follow hub.

use core::pin::Pin;

use futures::{
	FutureExt, pin_mut,
	stream::{self, BoxStream, StreamExt},
};
use subxt::utils::H256;

use super::hub_failure;
use crate::{
	chain::{ChainHeads, HashAndNumber, HeadEvent, Heads, WatchedHead},
	chain_runtime::{ChainRuntime, RuntimeFailure},
};

const HEADS: &str = "chain_heads";
const FINALIZED_BLOCK: &str = "chain_finalized_block";
const HEAD_EVENTS: &str = "chain_head_events";

type HeadEvents = BoxStream<'static, Result<HeadEvent, RuntimeFailure>>;

#[async_trait::async_trait]
impl ChainHeads for ChainRuntime {
	async fn heads(&self, genesis: H256) -> Result<Heads, RuntimeFailure> {
		let hub = self.follow_hub(genesis)?;
		hub.current().await.map_err(|error| hub_failure(HEADS, error))
	}

	async fn finalized_block(&self, genesis: H256) -> Result<HashAndNumber, RuntimeFailure> {
		let hub = self.follow_hub(genesis)?;
		let heads = hub.current().await.map_err(|error| hub_failure(FINALIZED_BLOCK, error))?;
		Ok(heads.finalized)
	}

	/// Returns once the follow has reported its heads, so a caller that
	/// opens the stream again after an error waits out a follow that cannot
	/// open instead of spinning on it.
	async fn head_events(&self, genesis: H256) -> Result<HeadEvents, RuntimeFailure> {
		let hub = self.follow_hub(genesis)?;
		// Asked for ahead of the streams, so a refused chain fails it in the
		// step that ends them. Only it carries the host's failure.
		let refused = hub.current().fuse();
		let mut finalized = hub.heads(WatchedHead::Finalized).peekable();
		let best = hub.heads(WatchedHead::Best);
		{
			let first = Pin::new(&mut finalized).peek().fuse();
			pin_mut!(refused, first);
			loop {
				futures::select_biased! {
					heads = refused => {
						heads.map_err(|error| hub_failure(HEAD_EVENTS, error))?;
					},
					first = first => {
						if first.is_none() {
							return Err(RuntimeFailure::unavailable_with_reason(
								HEAD_EVENTS,
								"the chain could not be followed",
							));
						}
						break;
					},
				}
			}
		}
		let finalized = finalized.map(|head| Ok(HeadEvent::Finalized(head)));
		let best = best.map(|head| Ok(HeadEvent::Best(head)));
		Ok(stream::select(finalized, best).boxed())
	}
}
