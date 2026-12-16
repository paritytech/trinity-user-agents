//! Reads the native token and the address prefix of each of a stack's
//! chains, and keeps them in the core database, where
//! [`StackServices::chain_config`] reads them.
//!
//! [`StackServices::chain_config`]: super::StackServices::chain_config

use core::{future::Future, ops::ControlFlow, time::Duration};

use subxt::utils::H256;

use super::{
	address_prefix::AddressPrefix, chain_property::ChainProperty, host_chain::HostChain,
	native_token::NativeToken,
};
use crate::{
	chain::{ChainSpec, WatchedStorage},
	chain_runtime::RuntimeFailure,
	ss58,
	store::{Db, DbError},
	time::{self, Backoff},
};

/// The pause before a chain that could not be read is asked again. It
/// doubles after each failure, up to [`LONGEST_RETRY`].
const FIRST_RETRY: Duration = Duration::from_secs(30);

/// The longest pause between two reads of a chain that does not answer.
const LONGEST_RETRY: Duration = Duration::from_secs(30 * 60);

/// What reading the native tokens and address prefixes of a stack's chains
/// reads from and writes to.
pub struct ChainPropertyReads<C> {
	/// The chains, by genesis hash, whose clock a read waits on before it
	/// asks a chain again.
	pub chain: C,
	/// The core database the tokens and prefixes are kept in.
	pub db: Db,
}

impl<C: ChainSpec + WatchedStorage> ChainPropertyReads<C> {
	/// Reads the native token and the address prefix of each of `chains` into
	/// the database, and calls `changed` whenever a chain's stored value
	/// changes.
	///
	/// The token comes from the chain's spec, at every launch. The prefix is
	/// the `System::SS58Prefix` constant of the chain's runtime at its
	/// finalized block. Reading it downloads hundreds of kilobytes of runtime
	/// metadata, so a launch reads it only for a chain with no prefix stored
	/// under its current genesis hash, and a runtime upgrade that changes the
	/// prefix takes effect only after the chain restarts from genesis. If the
	/// database cannot say which prefixes it holds, every prefix is read.
	///
	/// All reads run concurrently. A chain that fails is asked again after
	/// [`FIRST_RETRY`], with the pause doubling up to [`LONGEST_RETRY`], and
	/// keeps its stored value until it answers. Every failure is retried,
	/// since the core cannot tell a node's error from a native host refusing
	/// a chain its chain list does not have yet. A spec without a token, or a
	/// runtime without a `u16` prefix, drops the stored value, so the host's
	/// own config applies again.
	pub async fn run(self, chains: Vec<HostChain>, changed: impl Fn()) {
		let known_prefixes =
			AddressPrefix::stored(&self.db, &chains).await.unwrap_or_else(|error| {
				tracing::warn!(
					"reading every chain's address prefix, since none can be looked up: {error}"
				);
				Default::default()
			});
		let tokens = chains.iter().map(|chain| self.keep_token(chain, &changed));
		let prefixes = chains
			.iter()
			.filter(|chain| !known_prefixes.contains_key(&chain.chain_id))
			.map(|chain| self.keep_prefix(chain, &changed));
		futures::join!(futures::future::join_all(tokens), futures::future::join_all(prefixes));
	}

	async fn keep_token(&self, chain: &HostChain, changed: &impl Fn()) {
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

	async fn keep_prefix(&self, chain: &HostChain, changed: &impl Fn()) {
		let genesis = H256(chain.genesis_hash);
		let read_metadata = || async move {
			self.chain
				.client_at_finalized_head(genesis)
				.await
				.map(|client| client.metadata())
		};
		let metadata = self.until_answered(chain, "address prefix", read_metadata).await;
		let prefix = ss58::declared_prefix(&metadata).map(AddressPrefix);
		if prefix.is_none() {
			tracing::warn!(
				"the runtime of the stack's {} chain declares no address prefix",
				chain.role
			);
		}
		tell_host(
			chain,
			"address prefix",
			AddressPrefix::store(&self.db, chain, prefix).await,
			changed,
		);
	}

	/// What `attempt` answers for `chain`, asking again until it answers.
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
			async move {
				match answer.await {
					Ok(value) => ControlFlow::Break(value),
					Err(failure) => ControlFlow::Continue(failure),
				}
			}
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
