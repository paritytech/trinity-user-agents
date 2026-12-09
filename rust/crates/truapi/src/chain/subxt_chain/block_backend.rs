//! [`BlockBackend`] for `ChainRuntime`: what the chain's follow hub scanned
//! under a hold first, then a block its follow pins, then the legacy methods
//! for a block the hub does not hold.

use futures::future::try_join;
use sp_crypto_hashing::blake2_256;
use subxt::{
	SubstrateConfig,
	backend::Backend,
	client::OfflineClient,
	config::{
		Header,
		substrate::{SpecVersionForRange, SubstrateConfigBuilder},
	},
	error::DispatchError,
	events::{Events, Phase},
	metadata::ArcMetadata,
	utils::H256,
};
use tracing::debug;

use super::{failure, finalized_block, hub_failure, run_error};
use crate::{
	chain::{BlockBackend, DispatchOutcome, FinalizedHold, HashAndNumber, HeldFinalized},
	chain_runtime::{
		At, AtHeight, ChainRuntime, FollowHub, HubError, HubHold, LegacyConnection, RuntimeFailure,
		encode_hex, system_events_key,
	},
};

const DISPATCH_OUTCOME: &str = "dispatch_outcome";

#[async_trait::async_trait]
impl BlockBackend for ChainRuntime {
	async fn block_hash(&self, genesis: H256, number: u64) -> Result<Option<H256>, RuntimeFailure> {
		const METHOD: &str = "block_hash";
		let hub = self.follow_hub(genesis)?;
		match hub.at_height(number).await {
			Ok(AtHeight::Block(hash)) => return Ok(Some(hash)),
			Ok(AtHeight::AboveBest) => return Ok(None),
			Ok(AtHeight::Unread) => {},
			Err(error) => debug!(number, "reading a block hash on the legacy path: {error}"),
		}
		// A chain the host refuses fails here, under this read's own tag.
		let legacy = self.legacy(genesis).await.map_err(|failure| failure.tagged(METHOD))?;
		let hash = legacy_finalized_hash(&legacy, number, METHOD).await?;
		if let Some(hash) = hash {
			hub.note_finalized(HashAndNumber { hash, number });
		}
		Ok(hash)
	}

	async fn block_number(&self, genesis: H256, hash: H256) -> Result<Option<u64>, RuntimeFailure> {
		const METHOD: &str = "block_number";
		if let Ok(Some(number)) = self.follow_hub(genesis)?.number_of(hash).await {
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
		at: HashAndNumber,
	) -> Result<Option<Vec<H256>>, RuntimeFailure> {
		const METHOD: &str = "extrinsic_hashes";
		match hub_body(&self.follow_hub(genesis)?, at).await {
			Ok(hashes) => Ok(Some(hashes)),
			Err(error) => {
				debug!(block = ?at.hash, "reading a block body on the legacy path: {error}");
				let body = body(&self.legacy(genesis).await?, at.hash, METHOD).await?;
				Ok(body.as_deref().map(extrinsic_hashes))
			},
		}
	}

	async fn dispatch_outcome(
		&self,
		genesis: H256,
		at: HashAndNumber,
		extrinsic_hash: H256,
	) -> Result<Option<DispatchOutcome>, RuntimeFailure> {
		let hub = self.follow_hub(genesis)?;
		let (phase, outcome) = match hub_dispatch(&hub, at, extrinsic_hash).await {
			Ok(None) => return Ok(None),
			Ok(Some(dispatch)) => dispatch,
			Err(error) => {
				debug!(block = ?at.hash, "reading a dispatch outcome on the legacy path: {error}");
				let legacy = self.legacy(genesis).await?;
				let Some(phase) = extrinsic_phase(&legacy, at.hash, extrinsic_hash).await? else {
					return Ok(None);
				};
				let (events, metadata) = block_events(&legacy, at).await?;
				(phase, dispatch_event(&events, &metadata, phase)?)
			},
		};
		let outcome = outcome.ok_or_else(|| {
			RuntimeFailure::host_failure(
				DISPATCH_OUTCOME,
				format!("no dispatch event for {phase:?} of block {:?}", at.hash),
			)
		})?;
		Ok(Some(outcome))
	}

	async fn hold_finalized(&self, genesis: H256) -> Result<FinalizedHold, RuntimeFailure> {
		const METHOD: &str = "hold_finalized";
		let hub = self.follow_hub(genesis)?;
		let hold = hub.hold_finalized().await.map_err(|error| hub_failure(METHOD, error))?;
		Ok(FinalizedHold::new(hold))
	}
}

impl HeldFinalized for HubHold {
	fn update(&self, from: Option<u64>, until: Option<u64>) {
		HubHold::update(self, from, until);
	}
}

/// What the hub read of an extrinsic's inclusion in a block.
struct HubInclusion {
	/// The block the hub read, numbered by its follow.
	block: HashAndNumber,
	/// The extrinsic's position in the block's body.
	index: usize,
	/// The block's encoded `System.Events`, empty when the entry is absent.
	events: Vec<u8>,
	/// The spec version of the runtime that produced the block.
	spec_version: u32,
	/// That runtime's metadata.
	metadata: ArcMetadata,
}

impl HubInclusion {
	/// The block's events, decodable against the metadata of its runtime.
	/// Subxt builds events only on a client at a block, so one is built
	/// offline over a config that knows this block's runtime alone.
	fn decodable_events(&self) -> Result<Events<SubstrateConfig>, RuntimeFailure> {
		let number = self.block.number;
		let config = SubstrateConfigBuilder::new()
			.set_spec_version_for_block_ranges([SpecVersionForRange {
				block_range: number..number.saturating_add(1),
				spec_version: self.spec_version,
				// Decoding events reads the metadata alone.
				transaction_version: 0,
			}])
			.set_metadata_for_spec_versions([(self.spec_version, self.metadata.clone())])
			.build();
		let client = OfflineClient::new_with_config(config)
			.at_block(number)
			.map_err(|error| failure(DISPATCH_OUTCOME, error))?;
		Ok(client.events().from_bytes(self.events.clone()))
	}
}

/// What the hub's reads say of the dispatch of the extrinsic with
/// `extrinsic_hash` in block `at`: its phase, and the outcome its dispatch
/// event reports if the block has one. `None` when the block does not contain
/// the extrinsic. Any read the hub fails and any event that does not decode is
/// an error, which the legacy reads answer instead.
async fn hub_dispatch(
	hub: &FollowHub,
	at: HashAndNumber,
	extrinsic_hash: H256,
) -> Result<Option<(Phase, Option<DispatchOutcome>)>, RuntimeFailure> {
	let inclusion = hub_inclusion(hub, at, extrinsic_hash)
		.await
		.map_err(|error| hub_failure(DISPATCH_OUTCOME, error))?;
	let Some(inclusion) = inclusion else { return Ok(None) };
	let phase = extrinsic_index_phase(inclusion.index)?;
	let events = inclusion.decodable_events()?;
	Ok(Some((phase, dispatch_event(&events, &inclusion.metadata, phase)?)))
}

/// The hash of each extrinsic of `body`, in block order.
fn extrinsic_hashes(body: &[Vec<u8>]) -> Vec<H256> {
	body.iter().map(|extrinsic| H256(blake2_256(extrinsic))).collect()
}

/// The extrinsic hashes of block `at`, from what the hub scanned of it, else
/// read on the hub while its follow pins the block.
async fn hub_body(hub: &FollowHub, at: HashAndNumber) -> Result<Vec<H256>, HubError> {
	if let Some(scanned) = hub.scanned(at.hash).await? {
		return Ok(scanned.extrinsics.clone());
	}
	hub.run(At::Block(at), |lease| async move { lease.body().await })
		.await
		.map(|body| extrinsic_hashes(&body))
		.map_err(run_error)
}

/// The inclusion of the extrinsic with `extrinsic_hash` in block `at`. `None`
/// when the block does not contain the extrinsic.
///
/// It comes from what the hub scanned of the block, with the metadata of its
/// runtime resolved now. A block the hub did not scan is read on one lease:
/// the body, then the events and the metadata they decode against.
async fn hub_inclusion(
	hub: &FollowHub,
	at: HashAndNumber,
	extrinsic_hash: H256,
) -> Result<Option<HubInclusion>, HubError> {
	if let Some(scanned) = hub.scanned(at.hash).await? {
		let Some(index) = scanned.extrinsics.iter().position(|hash| *hash == extrinsic_hash) else {
			return Ok(None);
		};
		let spec_version = scanned.spec_version.ok_or_else(HubError::no_runtime)?;
		let metadata = hub.metadata_for(spec_version).await?;
		let (block, events) = (scanned.block, scanned.events.clone());
		return Ok(Some(HubInclusion { block, index, events, spec_version, metadata }));
	}
	hub.run(At::Block(at), |lease| async move {
		let hashes = extrinsic_hashes(&lease.body().await?);
		let Some(index) = hashes.iter().position(|hash| *hash == extrinsic_hash) else {
			return Ok(None);
		};
		let spec_version = lease.spec_version().ok_or_else(HubError::no_runtime)?;
		let (mut values, metadata) =
			try_join(lease.storage(vec![system_events_key()]), lease.metadata()).await?;
		let events = values.pop().flatten().unwrap_or_default();
		Ok(Some(HubInclusion { block: lease.block(), index, events, spec_version, metadata }))
	})
	.await
	.map_err(run_error)
}

/// The hash of the finalized block at `number`, read on the legacy path.
///
/// The connection's finalized number is read first, and a hash is taken only
/// for a height at or below it: above it the node answers with its best
/// chain, which a reorg can replace. `None` when the node has no block there
/// yet.
async fn legacy_finalized_hash(
	legacy: &LegacyConnection,
	number: u64,
	method: &'static str,
) -> Result<Option<H256>, RuntimeFailure> {
	let finalized = finalized_block(legacy, method).await?.number;
	let hash = legacy
		.backend
		.block_number_to_hash(number)
		.await
		.map_err(|error| failure(method, error))?;
	match hash {
		Some(block) if number <= finalized => Ok(Some(block.hash())),
		Some(_) => Err(RuntimeFailure::host_failure(
			method,
			format!("block {number} is above the node's finalized block {finalized}"),
		)),
		// Every height up to the finalized one has a block, so a missing hash
		// there is one the node cannot serve, not one that does not exist.
		None if number <= finalized => Err(RuntimeFailure::host_failure(
			method,
			format!("node cannot serve the hash of finalized block {number}"),
		)),
		None => Ok(None),
	}
}

/// The phase of the extrinsic at `index` of a block's body.
fn extrinsic_index_phase(index: usize) -> Result<Phase, RuntimeFailure> {
	let index = u32::try_from(index).map_err(|error| failure(DISPATCH_OUTCOME, error))?;
	Ok(Phase::ApplyExtrinsic(index))
}

/// The phase in which the extrinsic with `extrinsic_hash` ran in block `at`,
/// or `None` when the block is unknown or does not contain it.
async fn extrinsic_phase(
	legacy: &LegacyConnection,
	at: H256,
	extrinsic_hash: H256,
) -> Result<Option<Phase>, RuntimeFailure> {
	let Some(body) = body(legacy, at, DISPATCH_OUTCOME).await? else {
		return Ok(None);
	};
	let Some(index) = extrinsic_hashes(&body).iter().position(|hash| *hash == extrinsic_hash)
	else {
		return Ok(None);
	};
	extrinsic_index_phase(index).map(Some)
}

/// `System.Events` of block `at`, and the metadata their fields decode
/// against: that of the runtime that produced the block.
async fn block_events(
	legacy: &LegacyConnection,
	at: HashAndNumber,
) -> Result<(Events<SubstrateConfig>, ArcMetadata), RuntimeFailure> {
	let block = legacy
		.client
		.at_block_hash_and_number(at.hash, at.number)
		.await
		.map_err(|error| failure(DISPATCH_OUTCOME, error))?;
	let events = block.events().fetch().await.map_err(|error| failure(DISPATCH_OUTCOME, error))?;
	Ok((events, block.metadata()))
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
