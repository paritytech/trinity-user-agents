//! [`BlockBackend`] for `ChainRuntime`.

use core::future::{Future, ready};

use futures::stream::{self, BoxStream, StreamExt};

use sp_crypto_hashing::{blake2_256, twox_128};
use subxt::{
	SubstrateConfig,
	backend::Backend,
	config::Header,
	error::DispatchError,
	events::{Events, Phase},
	metadata::ArcMetadata,
	utils::H256,
};

use super::failure;
use crate::{
	chain::{
		BlockBackend, ChainHeads, DispatchOutcome, HashAndNumber, WatchedHead,
		storage_watch::offline_client,
	},
	chain_runtime::{
		At, ChainRuntime, HubError, Lease, LegacyConnection, RunError, RuntimeFailure, encode_hex,
	},
};

const DISPATCH_OUTCOME: &str = "dispatch_outcome";
/// Finalized blocks whose bodies are read at once.
const SCAN_CONCURRENCY: usize = 4;

#[async_trait::async_trait]
impl BlockBackend for ChainRuntime {
	async fn block_hash(&self, genesis: H256, number: u64) -> Result<Option<H256>, RuntimeFailure> {
		const METHOD: &str = "block_hash";
		let finalized = self.finalized_block(genesis).await?;
		if let Some(hash) = self.follow_hub(genesis).await?.finalized_hash(number) {
			return Ok(Some(hash));
		}
		// The follow reports no block finalized before it opened and none by
		// height above the finalized one.
		let legacy = self.legacy(genesis).await?;
		if let Some(block) = legacy
			.backend
			.block_number_to_hash(number)
			.await
			.map_err(|error| failure(METHOD, error))?
		{
			return Ok(Some(block.hash()));
		}
		// Every height up to the finalized one has a block, so a missing hash
		// there is one the node cannot serve, not one that does not exist.
		if number <= finalized.number {
			return Err(RuntimeFailure::host_failure(
				METHOD,
				format!("node cannot serve the hash of finalized block {number}"),
			));
		}
		Ok(None)
	}

	async fn block_number(&self, genesis: H256, hash: H256) -> Result<Option<u64>, RuntimeFailure> {
		const METHOD: &str = "block_number";
		self.finalized_block(genesis).await?;
		if let Some(number) = self.follow_hub(genesis).await?.block_number(hash) {
			return Ok(Some(number));
		}
		let header = self
			.legacy(genesis)
			.await?
			.backend
			.block_header(hash)
			.await
			.map_err(|error| failure(METHOD, error))?;
		Ok(header.map(|header| header.number()))
	}

	async fn extrinsic_hashes(
		&self,
		genesis: H256,
		at: H256,
	) -> Result<Option<Vec<H256>>, RuntimeFailure> {
		const METHOD: &str = "extrinsic_hashes";
		let pinned = |lease: Lease| async move { lease.body().await };
		let body = match self.on_lease(genesis, at, None, METHOD, pinned).await? {
			Some(body) => Some(body),
			None => body(&self.legacy(genesis).await?, at, METHOD).await?,
		};
		Ok(body.as_deref().map(hashes))
	}

	fn finalized_bodies(&self, genesis: H256) -> BoxStream<'static, (HashAndNumber, Vec<H256>)> {
		let chain = self.clone();
		let bodies = async move {
			let Ok(hub) = chain.follow_hub(genesis).await else {
				return stream::empty().boxed();
			};
			let finalized = hub.heads(WatchedHead::Finalized);
			let body = move |block: HashAndNumber| {
				let hub = hub.clone();
				async move {
					let pinned = |lease: Lease| async move { lease.body().await };
					let body = hub.run(At::Hash(block.hash), pinned).await.ok()?;
					Some((block, hashes(&body)))
				}
			};
			finalized.map(body).buffered(SCAN_CONCURRENCY).filter_map(ready).boxed()
		};
		stream::once(bodies).flatten().boxed()
	}

	async fn dispatch_outcome(
		&self,
		genesis: H256,
		at: HashAndNumber,
		extrinsic_hash: H256,
	) -> Result<Option<DispatchOutcome>, RuntimeFailure> {
		let pinned = |lease: Lease| async move {
			let events = [twox_128(b"System"), twox_128(b"Events")].concat();
			let events = lease.storage(vec![events]).await?.pop().flatten();
			Ok((lease.body().await?, events.unwrap_or_default(), lease.metadata().await?))
		};
		let read = self.on_lease(genesis, at.hash, Some(at.number), DISPATCH_OUTCOME, pinned);
		// The metadata the events decode against is that of the runtime that
		// produced the block.
		let (body, events, metadata) = match read.await? {
			Some((body, events, metadata)) => {
				let client =
					offline_client(metadata.clone()).map_err(|error| failure(DISPATCH_OUTCOME, error))?;
				(body, client.events().from_bytes(events), metadata)
			},
			None => {
				let legacy = self.legacy(genesis).await?;
				let Some(body) = body(&legacy, at.hash, DISPATCH_OUTCOME).await? else {
					return Ok(None);
				};
				let block = legacy
					.client
					.at_block_hash_and_number(at.hash, at.number)
					.await
					.map_err(|error| failure(DISPATCH_OUTCOME, error))?;
				let events = block.events().fetch().await;
				let events = events.map_err(|error| failure(DISPATCH_OUTCOME, error))?;
				(body, events, block.metadata())
			},
		};
		let Some(index) =
			body.iter().position(|extrinsic| H256(blake2_256(extrinsic)) == extrinsic_hash)
		else {
			return Ok(None);
		};
		let index = u32::try_from(index).map_err(|error| failure(DISPATCH_OUTCOME, error))?;
		let phase = Phase::ApplyExtrinsic(index);
		let outcome = dispatch_event(&events, &metadata, phase)?.ok_or_else(|| {
			RuntimeFailure::host_failure(
				DISPATCH_OUTCOME,
				format!("no dispatch event for {phase:?} of block {:?}", at.hash),
			)
		})?;
		Ok(Some(outcome))
	}
}

impl ChainRuntime {
	/// Runs `op` on a lease of the block with hash `at`, or answers `None`
	/// when the hub cannot report that block and the read is the legacy
	/// client's: the hub neither pins it nor, going by `number`, may yet
	/// report it.
	pub(super) async fn on_lease<T, F, Fut>(
		&self,
		genesis: H256,
		at: H256,
		number: Option<u64>,
		method: &'static str,
		op: F,
	) -> Result<Option<T>, RuntimeFailure>
	where
		T: Send,
		F: FnMut(Lease) -> Fut + Send,
		Fut: Future<Output = Result<T, HubError>> + Send,
	{
		let hub = self.follow_hub(genesis).await?;
		let finalized = self.finalized_block(genesis).await?;
		if hub.block_number(at).is_none() && number.is_none_or(|number| number <= finalized.number) {
			return Ok(None);
		}
		match hub.run(At::Hash(at), op).await {
			Ok(read) => Ok(Some(read)),
			Err(RunError::Hub(HubError::UnknownBlock)) => Ok(None),
			Err(error) => Err(error.into_failure(method)),
		}
	}
}

/// The hash of each extrinsic of `body`, in block order.
fn hashes(body: &[Vec<u8>]) -> Vec<H256> {
	body.iter().map(|extrinsic| H256(blake2_256(extrinsic))).collect()
}

/// The outcome the `System` dispatch event emitted in `phase` reports, or
/// `None` when there is no such event.
fn dispatch_event(
	events: &Events<SubstrateConfig>,
	metadata: &ArcMetadata,
	phase: Phase,
) -> Result<Option<DispatchOutcome>, RuntimeFailure> {
	for event in events.iter() {
		let event = event.map_err(|error| failure(DISPATCH_OUTCOME, error))?;
		if event.phase() != phase || event.pallet_name() != "System" {
			continue;
		}
		match event.event_name() {
			"ExtrinsicSuccess" => return Ok(Some(DispatchOutcome::Succeeded)),
			"ExtrinsicFailed" => {
				// The event alone proves the failure, so an error that does not
				// decode is reported as such instead of hiding the outcome.
				let fields = event.field_bytes();
				let error = DispatchError::decode_from(fields, metadata.clone()).map_or_else(
					|error| format!("undecodable dispatch error {}: {error}", encode_hex(fields)),
					|error| error.to_string(),
				);
				return Ok(Some(DispatchOutcome::Failed(error)));
			},
			_ => {},
		}
	}
	Ok(None)
}

/// The body of block `at`, or `None` when the node does not know the block.
/// A node that knows the header but not the body cannot prove what the block
/// contains, so that is an error.
async fn body(
	legacy: &LegacyConnection,
	at: H256,
	method: &'static str,
) -> Result<Option<Vec<Vec<u8>>>, RuntimeFailure> {
	if let Some(body) =
		legacy.backend.block_body(at).await.map_err(|error| failure(method, error))?
	{
		return Ok(Some(body));
	}
	let known = legacy
		.backend
		.block_header(at)
		.await
		.map_err(|error| failure(method, error))?
		.is_some();
	if known {
		return Err(RuntimeFailure::host_failure(
			method,
			format!("node cannot serve the body of block {at:?}"),
		));
	}
	Ok(None)
}
