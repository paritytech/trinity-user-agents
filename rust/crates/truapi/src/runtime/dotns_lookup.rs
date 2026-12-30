//! dotNS transport shared by the core's dotNS readers.
//!
//! A lookup reads Asset Hub through a lease on the best block of the core's
//! follow hub, so a sequence of storage reads and contract views sees one
//! consistent state. Every lookup shares the hub's one follow. No chain
//! metadata is needed.

use core::{
	future::Future,
	sync::atomic::{AtomicU64, Ordering},
	time::Duration,
};

use futures::future::join_all;
use subxt::utils::H256;
use tracing::{Instrument, Span, debug, instrument, warn};

use crate::{
	chain::{EvmContractError, RuntimeApiCaller},
	chain_runtime::{At, ChainRuntime, HubError, Lease, RunError},
	evm_contract::read_batch,
	host_logic::dotns_gateway::{DotnsError, DotnsTransport},
	time::within,
};

/// Budget for one step of a lookup: finding the block, one storage read, one
/// contract view. A step that stalls this long is not going to answer.
#[cfg(not(test))]
const OPERATION_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(test)]
const OPERATION_TIMEOUT: Duration = Duration::from_millis(100);

/// Step names a timed out lookup reports.
const FINDING_THE_BLOCK: &str = "finding the best Asset Hub block";
const STORAGE_READ: &str = "an Asset Hub storage read";
const RUNTIME_CALL: &str = "an Asset Hub runtime call";
const LOOKUP: &str = "dotns_lookup";

/// Numbers lookups so the lines of concurrent ones can be told apart.
static NEXT_LOOKUP: AtomicU64 = AtomicU64::new(1);

/// One block context for a sequence of dotNS reads: a lease on the core's
/// Asset Hub follow hub.
pub struct DotnsLookup {
	lease: Lease,
	span: Span,
}

impl DotnsLookup {
	/// Runs `op` on a lookup at Asset Hub's best block, so a record is visible
	/// as soon as it is included. `op` runs once more when the follow stops
	/// under it, so it must be safe to run twice.
	#[instrument(
		level = "debug",
		target = "truapi::dotns",
		name = "dotns_lookup",
		skip_all,
		fields(lookup = NEXT_LOOKUP.fetch_add(1, Ordering::Relaxed))
	)]
	pub async fn at_best_block<T, E, F, Fut>(
		chain: &ChainRuntime,
		asset_hub_chain_genesis_hash: [u8; 32],
		mut op: F,
	) -> Result<T, E>
	where
		E: From<DotnsError>,
		F: FnMut(Self) -> Fut + Send,
		Fut: Future<Output = Result<T, E>> + Send,
	{
		let unreadable = |error: HubError| DotnsError::Connection(error.into_failure(LOOKUP));
		let opened = async {
			let hub = chain
				.follow_hub(H256(asset_hub_chain_genesis_hash))
				.await
				.map_err(DotnsError::Connection)?;
			hub.current().await.map_err(unreadable)?;
			Ok(hub)
		};
		// This path does network I/O, can stall for `OPERATION_TIMEOUT`, and
		// fails closed into a refusal a caller cannot tell from "you were not
		// granted this", so say what it did.
		let hub = within(OPERATION_TIMEOUT, opened)
			.await
			.unwrap_or(Err(DotnsError::TimedOut { step: FINDING_THE_BLOCK }))
			.inspect_err(|error| {
				warn!(
					target: "truapi::dotns",
					reason = %error.reason(),
					"the dotNS lookup could not open at a best Asset Hub \
					 block; every grant behind it is refused"
				);
			})?;
		let span = Span::current();
		let on_lease = |lease: Lease| {
			debug!(target: "truapi::dotns", at = ?lease.block().hash, "reading dotNS at the best Asset Hub block");
			op(Self { lease, span: span.clone() })
		};
		match hub.run(At::Best, on_lease).await {
			Ok(read) => Ok(read),
			Err(RunError::Op(error)) => Err(error),
			Err(RunError::Hub(error)) => Err(unreadable(error).into()),
		}
	}
}

#[async_trait::async_trait]
impl DotnsTransport for DotnsLookup {
	/// Reads one storage value at the lookup's block. `Ok(None)` when absent.
	async fn storage(&mut self, key: Vec<u8>) -> Result<Option<Vec<u8>>, DotnsError> {
		let value = within(OPERATION_TIMEOUT, self.lease.storage(vec![key]))
			.await
			.map(|read| {
				let value = read.map(|values| values.into_iter().next().flatten());
				value.map_err(|error| DotnsError::Storage(error.to_string()))
			})
			.unwrap_or(Err(DotnsError::TimedOut { step: STORAGE_READ }))
			.inspect_err(|error| {
				self.span.in_scope(|| {
					debug!(target: "truapi::dotns", reason = %error.reason(), "dotNS storage read failed");
				});
			})?;
		self.span.in_scope(|| {
			debug!(
				target: "truapi::dotns",
				bytes = value.as_ref().map(Vec::len),
				"dotNS storage read returned"
			);
		});
		Ok(value)
	}

	/// Dry-runs a contract view via `ReviveApi_call` at the lookup's block and
	/// returns its data.
	///
	/// Views originate from the synthetic always-mapped account. They work
	/// regardless of the queried account's revive mapping.
	async fn view(&mut self, dest: &[u8; 20], input: Vec<u8>) -> Result<Vec<u8>, EvmContractError> {
		self.views(dest, vec![input])
			.await
			.pop()
			.expect("one requested view has one result")
	}

	async fn views(
		&mut self,
		dest: &[u8; 20],
		inputs: Vec<Vec<u8>>,
	) -> Vec<Result<Vec<u8>, EvmContractError>> {
		let span = self.span.clone();
		read_batch(self, dest, inputs)
			.await
			.inspect(|result| {
				span.in_scope(|| {
					debug!(
						target: "truapi::dotns",
						dest = %hex::encode(dest),
						outcome = match result {
							Ok(data) => format!("{} bytes", data.len()),
							Err(reason) => format!("failed: {reason}"),
						},
						"dotNS contract view returned"
					);
				});
			})
			.collect()
	}
}

#[async_trait::async_trait]
impl RuntimeApiCaller for DotnsLookup {
	async fn call(&mut self, function: &str, input: &[u8]) -> Result<Vec<u8>, subxt::Error> {
		self.call_batch(function, vec![input.to_vec()])
			.await
			.pop()
			.expect("one requested call has one result")
	}

	/// Starts every call at once, all on the lookup's block.
	async fn call_batch(
		&mut self,
		function: &str,
		inputs: Vec<Vec<u8>>,
	) -> Vec<Result<Vec<u8>, subxt::Error>> {
		let lease = &self.lease;
		join_all(inputs.iter().map(|input| async move {
			within(OPERATION_TIMEOUT, lease.call(function, input))
				.await
				.ok_or_else(|| subxt::Error::other_str(format!("{RUNTIME_CALL} timed out")))?
				.map_err(|error| subxt::Error::other_str(error.to_string()))
		}))
		.instrument(self.span.clone())
		.await
	}
}

#[cfg(test)]
mod tests;
