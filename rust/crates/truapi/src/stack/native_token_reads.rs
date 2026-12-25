//! Reads the native token of each of a stack's chains, and keeps it in the
//! core database, where [`StackServices::chain_facts`] reads it.
//!
//! [`StackServices::chain_facts`]: super::StackServices::chain_facts

use core::{ops::ControlFlow, time::Duration};

use super::{host_chain::HostChain, native_token::NativeToken};
use crate::{
	chain_runtime::{ChainRuntime, RuntimeFailure},
	store::Db,
	time::{self, Backoff, Timer},
};

/// The pause before a chain that could not be read is asked again. It
/// doubles after each failure, up to [`LONGEST_RETRY`].
const FIRST_RETRY: Duration = Duration::from_secs(30);

/// The longest pause between two reads of a chain that does not answer.
const LONGEST_RETRY: Duration = Duration::from_secs(30 * 60);

/// Reads the native token of a stack's chains into the core database.
pub struct NativeTokenReads<T> {
	/// The stack's chains, by genesis hash.
	pub chain: ChainRuntime,
	/// The clock a read waits on before it asks a chain again.
	pub timer: T,
	/// The core database the tokens are kept in.
	pub db: Db,
}

impl<T: Timer> NativeTokenReads<T> {
	/// Reads the native token of each of `chains` from its spec into the
	/// database, all chains at once, and calls `changed` whenever a stored
	/// token changes. A chain that gives no token drops the stored one.
	///
	/// A chain that does not answer keeps its stored token and is asked again
	/// after [`FIRST_RETRY`], less often each time.
	pub async fn run(self, chains: Vec<HostChain>, changed: impl Fn()) {
		let tokens = chains.iter().map(|chain| self.keep_token(chain, &changed));
		futures::future::join_all(tokens).await;
	}

	/// Reads the token of `chain` and keeps it, asking again after every
	/// failure, since the core cannot tell a node's error from a native host
	/// refusing a chain its chain list does not have yet.
	async fn keep_token(&self, chain: &HostChain, changed: &impl Fn()) {
		let mut backoff = Backoff::new(FIRST_RETRY, LONGEST_RETRY);
		let read_spec = || async {
			let spec = self.chain.spec_properties("chain_spec_properties", &chain.genesis_hash);
			spec.await.map_or_else(ControlFlow::Continue, ControlFlow::Break)
		};
		let pause_after = |failure: RuntimeFailure| {
			tracing::info!(
				"reading the native token of the stack's {} chain again later: {failure}",
				chain.role,
			);
			backoff.next_pause()
		};
		let properties = time::retry_on(&self.timer, read_spec, pause_after).await;
		let token = NativeToken::from_properties(&properties);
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
}

#[cfg(test)]
mod tests;
