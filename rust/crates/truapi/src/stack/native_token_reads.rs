//! Reads the native token of each of a stack's chains from the chain's spec,
//! and keeps it in the core database, where [`StackServices::chain_config`]
//! reads it.
//!
//! [`StackServices::chain_config`]: super::StackServices::chain_config

use core::{ops::ControlFlow, time::Duration};

use subxt::utils::H256;

use super::{chain_property, host_chain::HostChain, native_token::NativeToken};
use crate::{
	chain::ChainSpec,
	chain_runtime::{RuntimeFailure, RuntimeFailureKind},
	store::Db,
	time::{Backoff, Timer, retry_on},
};

/// How long a read waits before it asks a chain that could not be reached
/// again. The pause doubles after each failure, up to [`LONGEST_RETRY`].
const FIRST_RETRY: Duration = Duration::from_secs(30);

/// The longest a read waits between two attempts on a chain that cannot be
/// reached.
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
	/// Reads the native token of each of `chains`, the chains of the services
	/// the host launched with, from the chain's spec, and keeps it in the
	/// database.
	///
	/// The chains are read side by side, so one that does not answer holds
	/// up no other. A chain that cannot be reached is asked again after
	/// thirty seconds, and after pauses that double up to half an hour. A
	/// chain that answers with an error keeps what the database held for it,
	/// and is not asked again. A spec that names no token keeps none for its
	/// chain, and the chain config [`StackServices::chain_config`] writes
	/// lists that chain's token as the host's own config does. Both are
	/// logged. Calls `changed` each time what it keeps for a chain differs
	/// from what the database held for it, which can change that chain
	/// config. A failed write to the database is logged.
	///
	/// [`StackServices::chain_config`]: super::StackServices::chain_config
	pub async fn run(self, chains: Vec<HostChain>, changed: impl Fn()) {
		let reads = chains.iter().map(|chain| self.read_and_keep(chain, &changed));
		futures::future::join_all(reads).await;
	}

	async fn read_and_keep(&self, chain: &HostChain, changed: &impl Fn()) {
		let token = match self.read(chain).await {
			Ok(token) => token,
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
		match chain_property::store(&self.db, chain, token).await {
			Ok(true) => changed(),
			Ok(false) => {},
			Err(error) => tracing::warn!(
				"the native token of the stack's {} chain cannot be kept: {error}",
				chain.role,
			),
		}
	}

	/// The token `chain`'s spec names, asking again while the chain cannot be
	/// reached.
	async fn read(&self, chain: &HostChain) -> Result<Option<NativeToken>, RuntimeFailure> {
		let specs = &self.chain;
		let mut backoff = Backoff::new(FIRST_RETRY, LONGEST_RETRY);
		let attempt = || async move {
			match specs.properties(H256(chain.genesis_hash)).await {
				Err(failure) if failure.kind() == RuntimeFailureKind::Unavailable => {
					ControlFlow::Continue(failure)
				},
				answer => ControlFlow::Break(answer),
			}
		};
		let pause_after = |failure: RuntimeFailure| {
			tracing::info!(
				"reading the native token of the stack's {} chain again later: {failure}",
				chain.role,
			);
			backoff.next_pause()
		};
		let properties = retry_on(&self.timer, attempt, pause_after).await?;
		Ok(NativeToken::from_properties(&properties))
	}
}

#[cfg(test)]
mod tests;
