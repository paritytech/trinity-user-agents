//! [`TxSubmitter`] for `ChainRuntime`.

use core::error::Error;

use futures::{
	future,
	stream::{self, BoxStream, StreamExt},
};
use subxt::{
	SubstrateConfig,
	client::OnlineClientAtBlockImpl,
	tx::{TransactionProgress, TransactionStatus},
	utils::H256,
};

use super::{failure, is_transport_failure};
use crate::{
	chain::{EncodedExtrinsic, TxSubmitter, WatchEvent},
	chain_runtime::{ChainRuntime, RuntimeFailure},
};

const SUBMIT_AND_WATCH: &str = "submit_and_watch";

#[async_trait::async_trait]
impl TxSubmitter for ChainRuntime {
	async fn submit_and_watch(
		&self,
		genesis: H256,
		extrinsic: &EncodedExtrinsic,
	) -> Result<BoxStream<'static, WatchEvent>, RuntimeFailure> {
		let hash = extrinsic.hash();
		let progress = self.submit(genesis, extrinsic).await?;
		let chain = self.clone();
		let mut settled = false;
		// The `None` behind the watch's events marks its end, which is the
		// only word of a watch that ends with no terminal event.
		let events =
			watch_events(progress)
				.map(Some)
				.chain(stream::iter([None]))
				.filter_map(move |event| {
					match &event {
						Some(WatchEvent::Invalid(_) | WatchEvent::Dropped(_)) => {
							chain.note_rejected(genesis, hash);
						},
						Some(WatchEvent::Error(_)) => chain.note_uncertain(genesis, hash),
						None if !settled => chain.note_uncertain(genesis, hash),
						Some(_) | None => {},
					}
					settled |= event.as_ref().is_some_and(WatchEvent::is_terminal);
					future::ready(event)
				});
		Ok(events.boxed())
	}
}

impl ChainRuntime {
	/// Send `extrinsic` through the shared chainHead client and start
	/// watching it.
	async fn submit(
		&self,
		genesis: H256,
		extrinsic: &EncodedExtrinsic,
	) -> Result<
		TransactionProgress<SubstrateConfig, OnlineClientAtBlockImpl<SubstrateConfig>>,
		RuntimeFailure,
	> {
		let hash = extrinsic.hash();
		let transaction = self
			.online_client(genesis.as_bytes())
			.await?
			.tx()
			.await
			.map_err(|error| failure(SUBMIT_AND_WATCH, error))?
			.from_bytes(extrinsic.bytes().to_vec());
		self.note_submitted(genesis, hash);
		transaction.submit_and_watch().await.map_err(|error| {
			self.note_submit_failed(genesis, hash, &error);
			failure(SUBMIT_AND_WATCH, error)
		})
	}

	/// Records that the extrinsic `hash` is being submitted, so its nonce is
	/// taken until the chain includes it, the node gives it up, or nothing
	/// says any more whether the node holds it.
	pub fn note_submitted(&self, genesis: H256, hash: H256) {
		self.nonce_tracker().lock().unwrap().note_submitted(genesis, hash);
	}

	/// Records that submitting the extrinsic `hash` failed with `error`. An
	/// answer from the node forgets the extrinsic. A transport failure leaves
	/// it uncertain, since the node may or may not have taken it.
	pub fn note_submit_failed(&self, genesis: H256, hash: H256, error: &(dyn Error + 'static)) {
		if is_transport_failure(error) {
			self.note_uncertain(genesis, hash);
		} else {
			self.note_rejected(genesis, hash);
		}
	}

	/// Records that nothing says whether the node still holds the submitted
	/// extrinsic `hash`, as when its watch failed or ended with no verdict.
	/// It stays tracked without holding its nonce, and holds it again if it
	/// is submitted again.
	pub fn note_uncertain(&self, genesis: H256, hash: H256) {
		self.nonce_tracker().lock().unwrap().note_uncertain(genesis, hash);
	}

	/// Records that the node refused or dropped the extrinsic `hash`, which
	/// frees its nonce.
	pub fn note_rejected(&self, genesis: H256, hash: H256) {
		self.nonce_tracker().lock().unwrap().forget(genesis, hash);
	}
}

/// The watch events of `progress`, up to and including the terminal one. The
/// watch is dropped with its terminal event, so the subscription does not
/// outlive it.
fn watch_events(
	progress: TransactionProgress<SubstrateConfig, OnlineClientAtBlockImpl<SubstrateConfig>>,
) -> BoxStream<'static, WatchEvent> {
	stream::unfold(Some(progress), |progress| async move {
		let mut progress = progress?;
		loop {
			let event = match progress.next().await? {
				Ok(TransactionStatus::Validated | TransactionStatus::Broadcasted) => continue,
				Ok(TransactionStatus::NoLongerInBestBlock) => WatchEvent::NoLongerInBestBlock,
				Ok(TransactionStatus::InBestBlock(block)) => {
					WatchEvent::InBestBlock(block.block_hash())
				},
				Ok(TransactionStatus::InFinalizedBlock(block)) => {
					WatchEvent::InFinalizedBlock(block.block_hash())
				},
				Ok(TransactionStatus::Invalid { message }) => WatchEvent::Invalid(message),
				Ok(TransactionStatus::Dropped { message }) => WatchEvent::Dropped(message),
				Ok(TransactionStatus::Error { message }) => WatchEvent::Error(message),
				Err(error) => WatchEvent::Error(error.to_string()),
			};
			let next = (!event.is_terminal()).then_some(progress);
			return Some((event, next));
		}
	})
	.boxed()
}
