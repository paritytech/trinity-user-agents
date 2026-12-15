//! Reads the native token and the address prefix of each of a stack's
//! chains, and keeps them in the core database, where
//! [`StackServices::chain_config`] reads them.
//!
//! [`StackServices::chain_config`]: super::StackServices::chain_config

use core::{future::Future, ops::ControlFlow, time::Duration};

use subxt::utils::H256;

use super::{
	address_prefix::AddressPrefix, chain_property, host_chain::HostChain, native_token::NativeToken,
};
use crate::{
	chain::{self, ChainSpec, WatchedStorage},
	chain_runtime::{RuntimeFailure, RuntimeFailureKind},
	store::{Db, DbError},
	time::{self, Backoff, Timer},
};

/// How long a read waits before it asks a chain that could not be reached
/// again. The pause doubles after each failure, up to [`LONGEST_RETRY`].
const FIRST_RETRY: Duration = Duration::from_secs(30);

/// The longest a read waits between two attempts on a chain that cannot be
/// reached.
const LONGEST_RETRY: Duration = Duration::from_secs(30 * 60);

/// What reading the native tokens and address prefixes of a stack's chains
/// reads from and writes to.
pub struct ChainPropertyReads<C, T> {
	/// The chains, by genesis hash.
	pub chain: C,
	/// What a read waits on before it asks a chain again.
	pub timer: T,
	/// The core database the tokens and prefixes are kept in.
	pub db: Db,
}

impl<C: ChainSpec + WatchedStorage, T: Timer> ChainPropertyReads<C, T> {
	/// Reads the native token and the address prefix of each of `chains`,
	/// the chains of the services the host launched with, and keeps them in
	/// the database.
	///
	/// The token comes from the chain's spec and is read at every launch. The
	/// prefix comes from the `System::SS58Prefix` constant of the chain's
	/// runtime at its finalized block. Reading it downloads the runtime's
	/// metadata, which runs to hundreds of kilobytes, so a launch reads it
	/// only for a chain the database keeps no prefix for under its current
	/// genesis hash. A runtime upgrade that changes the prefix takes effect
	/// only after the chain restarts from genesis.
	///
	/// All reads run side by side, so a chain that does not answer holds up
	/// no other. A chain that cannot be reached is asked again after thirty
	/// seconds, then after pauses that double up to half an hour. A chain
	/// that answers with an error keeps what the database held for it and is
	/// not asked again. A spec that names no token, or a runtime that
	/// declares no `u16` prefix, keeps none for its chain, and the chain
	/// config [`StackServices::chain_config`] writes lists that value as the
	/// host's own config does. Both cases are logged. Calls `changed` each
	/// time what it keeps for a chain differs from what the database held,
	/// which can change that chain config. Database failures are logged, and
	/// if the database cannot say which prefixes it holds, every prefix is
	/// read.
	///
	/// [`StackServices::chain_config`]: super::StackServices::chain_config
	pub async fn run(self, chains: Vec<HostChain>, changed: impl Fn()) {
		let known_prefixes = chain_property::stored::<AddressPrefix>(&self.db, &chains)
			.await
			.unwrap_or_else(|error| {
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
		let token = match self
			.until_reached(chain, "native token", || self.chain.properties(genesis))
			.await
		{
			Ok(properties) => NativeToken::from_properties(&properties),
			Err(failure) => {
				tracing::warn!(
					"the native token of the stack's {} chain cannot be read: {failure}",
					chain.role,
				);
				return;
			},
		};
		if token.is_none() {
			tracing::warn!("the spec of the stack's {} chain names no native token", chain.role);
		}
		tell_host(
			chain,
			"native token",
			chain_property::store(&self.db, chain, token).await,
			changed,
		);
	}

	async fn keep_prefix(&self, chain: &HostChain, changed: &impl Fn()) {
		let genesis = H256(chain.genesis_hash);
		let metadata = || async move {
			self.chain
				.client_at_finalized_head(genesis)
				.await
				.map(|client| client.metadata())
		};
		let prefix = match self.until_reached(chain, "address prefix", metadata).await {
			Ok(metadata) => chain::declared_ss58_prefix(&metadata).map(AddressPrefix),
			Err(failure) => {
				tracing::warn!(
					"the address prefix of the stack's {} chain cannot be read: {failure}",
					chain.role,
				);
				return;
			},
		};
		if prefix.is_none() {
			tracing::warn!(
				"the runtime of the stack's {} chain declares no address prefix",
				chain.role
			);
		}
		tell_host(
			chain,
			"address prefix",
			chain_property::store(&self.db, chain, prefix).await,
			changed,
		);
	}

	/// What `attempt` answers for `chain`, asking again while the chain cannot
	/// be reached.
	async fn until_reached<V, Answer>(
		&self,
		chain: &HostChain,
		property: &str,
		attempt: impl Fn() -> Answer,
	) -> Result<V, RuntimeFailure>
	where
		Answer: Future<Output = Result<V, RuntimeFailure>>,
	{
		let mut backoff = Backoff::new(FIRST_RETRY, LONGEST_RETRY);
		let attempt = || {
			let answer = attempt();
			async move {
				match answer.await {
					Err(failure) if failure.kind() == RuntimeFailureKind::Unavailable => {
						ControlFlow::Continue(failure)
					},
					answer => ControlFlow::Break(answer),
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
