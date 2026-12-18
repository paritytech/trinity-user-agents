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
	chain_runtime::{ChainRuntime, RuntimeFailure},
	ss58,
	store::{Db, DbError},
	time::{self, Backoff, Timer},
};

/// The pause before a chain that could not be read is asked again. It
/// doubles after each failure, up to [`LONGEST_RETRY`].
const FIRST_RETRY: Duration = Duration::from_secs(30);

/// The longest pause between two reads of a chain that does not answer.
const LONGEST_RETRY: Duration = Duration::from_secs(30 * 60);

/// Reads the native token and address prefix of a stack's chains into the
/// core database.
pub struct ChainPropertyReads<T> {
	/// The stack's chains, by genesis hash.
	pub chain: ChainRuntime,
	/// The clock a read waits on before it asks a chain again.
	pub timer: T,
	/// The core database the tokens and prefixes are kept in.
	pub db: Db,
}

impl<T: Timer> ChainPropertyReads<T> {
	/// Reads the native token and the address prefix of each of `chains` into
	/// the database, all chains at once, and calls `changed` whenever a stored
	/// value changes. A chain that gives no token or no prefix drops the
	/// stored one.
	///
	/// The token is read from the chain's spec at every launch. The prefix
	/// needs the runtime metadata, hundreds of kilobytes, so a launch reads it
	/// only for a chain with none stored under its current cache key, and an
	/// upgrade that changes it takes effect once the chain restarts from
	/// genesis or its stack starts a new generation. A chain that does not
	/// answer keeps its stored values and is asked again after
	/// [`FIRST_RETRY`], less often each time.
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
		let properties = self
			.until_answered(chain, "native token", || {
				self.chain.spec_properties("chain_spec_properties", &chain.genesis_hash)
			})
			.await;
		let token = NativeToken::from_properties(&properties);
		if token.is_none() {
			tracing::warn!("the spec of the stack's {} chain names no native token", chain.role);
		}
		tell_host(chain, "native token", NativeToken::store(&self.db, chain, token).await, changed);
	}

	async fn keep_prefix(&self, chain: &HostChain, changed: &impl Fn()) {
		use crate::chain::WatchedStorage;

		let genesis = H256(chain.genesis_hash);
		let read_metadata = || async move {
			self.chain
				.client_at_finalized_head(genesis)
				.await
				.map(|client| client.metadata())
		};
		let metadata = self.until_answered(chain, "address prefix", read_metadata).await;
		let prefix = ss58::declared_prefix(&metadata).and_then(AddressPrefix::try_new);
		if prefix.is_none() {
			tracing::warn!(
				"the runtime of the stack's {} chain declares no usable address prefix",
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
		time::retry_on(&self.timer, attempt, pause_after).await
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
