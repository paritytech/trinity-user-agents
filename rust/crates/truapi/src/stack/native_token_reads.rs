//! Reads the native token of each of a stack's chains from the chain's spec,
//! and keeps it in the core database, where [`StackServices::chain_config`]
//! reads it.
//!
//! [`StackServices::chain_config`]: super::StackServices::chain_config

use core::{ops::ControlFlow, time::Duration};

use subxt::utils::H256;

use super::{host_chain::HostChain, native_token::NativeToken};
use crate::{
	chain::ChainSpec,
	chain_runtime::RuntimeFailure,
	store::Db,
	time::{Backoff, Timer, retry_on},
};

/// The pause before a chain that could not be read is asked again. It
/// doubles after each failure, up to [`LONGEST_RETRY`].
const FIRST_RETRY: Duration = Duration::from_secs(30);

/// The longest pause between two reads of a chain that does not answer.
const LONGEST_RETRY: Duration = Duration::from_secs(30 * 60);

/// What reading the native tokens of a stack's chains reads from and writes
/// to.
pub struct NativeTokenReads<C, T> {
	/// The chains, by genesis hash.
	pub chain: C,
	/// What a read waits on before it asks a chain again.
	pub timer: T,
	/// The core database the tokens are kept in.
	pub db: Db,
}

impl<C: ChainSpec, T: Timer> NativeTokenReads<C, T> {
	/// Reads the native token of each of `chains` from its spec into the
	/// database, and calls `changed` whenever a chain's stored token changes.
	///
	/// The chains are read concurrently. A chain that fails is asked again
	/// after [`FIRST_RETRY`], with the pause doubling up to [`LONGEST_RETRY`],
	/// and keeps its stored token until it answers. Every failure is retried,
	/// since the core cannot tell a node's error from a native host refusing
	/// a chain its chain list does not have yet. A spec without a token drops
	/// the stored one, so the host's own config applies again.
	pub async fn run(self, chains: Vec<HostChain>, changed: impl Fn()) {
		let reads = chains.iter().map(|chain| self.read_and_keep(chain, &changed));
		futures::future::join_all(reads).await;
	}

	async fn read_and_keep(&self, chain: &HostChain, changed: &impl Fn()) {
		use super::chain_property::ChainProperty;

		let token = self.read(chain).await;
		if token.is_none() {
			tracing::warn!("the spec of the stack's {} chain names no native token", chain.role);
		}
		match NativeToken::store(&self.db, chain, token).await {
			Ok(true) => changed(),
			Ok(false) => {},
			Err(error) => tracing::warn!(
				"the native token of the stack's {} chain cannot be kept: {error}",
				chain.role,
			),
		}
	}

	/// The token `chain`'s spec names, asking again until the chain answers.
	async fn read(&self, chain: &HostChain) -> Option<NativeToken> {
		let specs = &self.chain;
		let mut backoff = Backoff::new(FIRST_RETRY, LONGEST_RETRY);
		let attempt = || async move {
			match specs.properties(H256(chain.genesis_hash)).await {
				Ok(properties) => ControlFlow::Break(properties),
				Err(failure) => ControlFlow::Continue(failure),
			}
		};
		let pause_after = |failure: RuntimeFailure| {
			tracing::info!(
				"reading the native token of the stack's {} chain again later: {failure}",
				chain.role,
			);
			backoff.next_pause()
		};
		let properties = retry_on(&self.timer, attempt, pause_after).await;
		NativeToken::from_properties(&properties)
	}
}

#[cfg(test)]
mod tests;
