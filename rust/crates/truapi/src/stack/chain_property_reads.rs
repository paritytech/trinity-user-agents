//! Reads the native token of each of a stack's chains, and keeps it in the
//! core database, where [`StackServices::chain_config`] reads it.
//!
//! [`StackServices::chain_config`]: super::StackServices::chain_config

use core::{future::Future, ops::ControlFlow, time::Duration};

use subxt::utils::H256;

use super::{host_chain::HostChain, native_token::NativeToken};
use crate::{
	chain::{ChainSpec, WatchedStorage},
	chain_runtime::RuntimeFailure,
	store::{Db, DbError},
	time::{self, Backoff},
};

/// The pause before a chain that could not be read is asked again. It
/// doubles after each failure, up to [`LONGEST_RETRY`].
const FIRST_RETRY: Duration = Duration::from_secs(30);

/// The longest pause between two reads of a chain that does not answer.
const LONGEST_RETRY: Duration = Duration::from_secs(30 * 60);

/// Reads the native token of a stack's chains into the core database.
pub struct ChainPropertyReads<C> {
	/// The stack's chains, by genesis hash, and the clock a read waits on
	/// before it asks one again.
	pub chain: C,
	/// The core database the tokens are kept in.
	pub db: Db,
}

impl<C: ChainSpec + WatchedStorage> ChainPropertyReads<C> {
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

	async fn keep_token(&self, chain: &HostChain, changed: &impl Fn()) {
		use super::chain_property::ChainProperty;

		let genesis = H256(chain.genesis_hash);
		let properties = self
			.until_answered(chain, "native token", || self.chain.properties(genesis))
			.await;
		let token = NativeToken::from_properties(&properties);
		if token.is_none() {
			tracing::warn!("the spec of the stack's {} chain names no native token", chain.role);
		}
		tell_host(chain, "native token", NativeToken::store(&self.db, chain, token).await, changed);
	}

	/// What `attempt` answers for `chain`, asking again after every failure,
	/// since the core cannot tell a node's error from a native host refusing
	/// a chain its chain list does not have yet.
	async fn until_answered<V, Answer>(
		&self,
		chain: &HostChain,
		property: &str,
		attempt: impl Fn() -> Answer,
	) -> V
	where
		Answer: Future<Output = Result<V, RuntimeFailure>>,
	{
		let mut backoff = Backoff::new(FIRST_RETRY, LONGEST_RETRY);
		let attempt = || {
			let answer = attempt();
			async move { answer.await.map_or_else(ControlFlow::Continue, ControlFlow::Break) }
		};
		let pause_after = |failure: RuntimeFailure| {
			tracing::info!(
				"reading the {property} of the stack's {} chain again later: {failure}",
				chain.role,
			);
			backoff.next_pause()
		};
		let timer = self.chain.timer();
		time::retry_on(&*timer, attempt, pause_after).await
	}
}

/// Calls `changed` when keeping `chain`'s `property` changed what the
/// database held, and logs a failed write.
fn tell_host(chain: &HostChain, property: &str, kept: Result<bool, DbError>, changed: &impl Fn()) {
	match kept {
		Ok(true) => changed(),
		Ok(false) => {},
		Err(error) => tracing::warn!(
			"the {property} of the stack's {} chain cannot be kept: {error}",
			chain.role,
		),
	}
}

#[cfg(test)]
mod tests;
