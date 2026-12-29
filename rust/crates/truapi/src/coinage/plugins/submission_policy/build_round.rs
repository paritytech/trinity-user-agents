//! [`BuildRound`]: decides and builds one batch of waiting transactions.
//!
//! [`coin_spend`], [`unload`] and [`load`] decide about one transaction each, by its kind.

mod batch_builder;
mod coin_spend;
mod decision;
mod inputs;
mod load;
mod planned;
mod token_assignment;
mod unload;

use core::time::Duration;
use std::{collections::HashMap, sync::Arc};

use self::decision::{EndReason, end_transaction, is_cancelled};
use super::{
	ask_again, policy_error,
	retries::{ChainClock, WaitLimit, find_wait_limit, retry_for_attempt},
};
use crate::{
	chain::Heads,
	coinage::{
		ChainParams, Snapshot,
		assembly::{AssetKeys, KeysUnavailable},
		asset_reader::AssetReader,
		ledger::{self, AssetRecord},
		operation::Retry,
		plugins::{CoinageDeps, LayerState},
		registration::RecordFacts,
	},
	durable::{DeferredDurableTx, DurableTxId, PolicyError, Preparation},
	installation_registry::{RegistryWrite, is_registered},
	store::DbError,
};

/// One batch of waiting transactions, and the state that it is decided and built in.
pub struct BuildRound {
	deps: Arc<CoinageDeps>,
	/// The ledger.
	view: Snapshot,
	/// The finalized and the best block. Everything that the round reads from the chain is
	/// read at the best one.
	heads: Heads,
	/// What the running layer shares.
	layer: LayerState,
	/// The keys of the layer's own coins and entries.
	keys: AssetKeys,
	/// The current time, in Unix seconds.
	now: u64,
	/// The time of the best block in Unix seconds, or `now` if that is earlier.
	///
	/// The deadline of a missing input is compared with this time. Once it has passed by
	/// then, the best block is from after the deadline and proves that the input did not
	/// come in time. A node that shows an old block, or a clock that is ahead, cannot end
	/// a transaction too early.
	proven_time: u64,
	/// How long the round waits for everything that it reads about its unload tokens.
	token_read_limit: Duration,
}

impl BuildRound {
	/// Reads the state now. None while nothing may be built: before the layer has
	/// started, while the runtime check fails or the seed is unavailable, before the
	/// installation is registered, and on a node that is behind.
	pub async fn open(
		deps: &Arc<CoinageDeps>,
		token_read_limit: Duration,
	) -> Result<Option<Self>, PolicyError> {
		let layer = deps.layer_state.current();
		let Some(layer) = layer.filter(|layer| !layer.check_failed) else { return Ok(None) };
		let Some(keys) = load_keys(deps).await? else { return Ok(None) };
		let view = read_ledger_once_registered(deps).await.map_err(policy_error)?;
		let Some(view) = view else { return Ok(None) };

		// The heads are read after the ledger. So the finalized block is not older than any
		// final result in `view`, and what it shows cannot contradict that result.
		let heads = deps.people.coinage.heads().await.map_err(policy_error)?;
		if view.is_node_behind(heads.best.number, &deps.stack_run) {
			let best = heads.best.number;
			tracing::warn!(best, "the node is behind, so no coinage transaction is built");
			return Ok(None);
		}
		let now = (deps.clock)();
		let block_time = deps.people.coinage.time_at(heads.best.hash).await;
		let proven_time = now.min(block_time.map_err(policy_error)?);
		Ok(Some(Self {
			deps: deps.clone(),
			view,
			heads,
			layer,
			keys,
			now,
			proven_time,
			token_read_limit,
		}))
	}

	/// The answer for each transaction of `batch`.
	///
	/// Decides every transaction first. Then gives each unload a token of its own, and
	/// builds everything that can be built side by side.
	pub async fn prepare_batch(
		&self,
		batch: &[DeferredDurableTx],
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError> {
		let decided = self.decide_batch(batch).await;
		let assigned = self.assign_tokens(decided.unloads).await;
		let builds = decided.builds.into_iter().chain(assigned.paid).collect();
		let built = self.run_builds(builds).await;

		let mut answers = decided.answers;
		answers.extend(assigned.unpaid);
		answers.extend(self.end_cancelled(built).await?);
		Ok(answers)
	}

	/// The answers `built`, in which each transaction ends whose operation was cancelled
	/// since the round began. The proofs of a build take long enough for that.
	async fn end_cancelled(
		&self,
		mut built: HashMap<DurableTxId, Preparation>,
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError> {
		if built.is_empty() {
			return Ok(built);
		}
		let view = self.deps.store.read(ledger::snapshot).await.map_err(policy_error)?;
		for (record, answer) in &mut built {
			let facts = view.registrations().record(*record);
			if facts.is_some_and(|facts| is_cancelled(facts, &view)) {
				*answer = end_transaction(*record, EndReason::Cancelled, &view);
			}
		}
		Ok(built)
	}

	/// The parameters of the last runtime check that passed.
	fn params(&self) -> &ChainParams {
		&self.layer.params
	}

	/// A reader of the best block.
	fn best_block_reader(&self) -> AssetReader<'_> {
		AssetReader::new(&self.deps.people, self.heads.best.hash, &self.keys)
	}

	/// How long the waiting transaction `facts` may wait for a missing input.
	fn find_wait_limit(&self, retry: Retry, facts: &RecordFacts) -> WaitLimit {
		find_wait_limit(retry, facts, &self.view, self.chain_clock())
	}

	/// The retry rule that an attempt of `facts` is stored with.
	fn retry_for_attempt(&self, retry: Retry, facts: &RecordFacts) -> Retry {
		retry_for_attempt(retry, facts, &self.view, self.chain_clock())
	}

	fn chain_clock(&self) -> ChainClock {
		ChainClock {
			now: self.now,
			finalized: self.heads.finalized.number,
			block_time: self.params().config().block_time,
		}
	}

	/// The outputs of `facts` with their denominations. None when one has none, which is
	/// so only for the output of a claim whose coin nobody has seen.
	fn find_outputs(&self, facts: &RecordFacts) -> Option<Vec<AssetRecord>> {
		let outputs = facts.assets.outputs.iter();
		outputs.map(|output| self.view.asset(output).copied()).collect()
	}
}

/// The keys of the layer's own assets. None while the seed is unavailable.
async fn load_keys(deps: &CoinageDeps) -> Result<Option<AssetKeys>, PolicyError> {
	match AssetKeys::load(&*deps.seed).await {
		Ok(keys) => Ok(Some(keys)),
		Err(KeysUnavailable::Seed) => Ok(None),
		Err(error @ KeysUnavailable::Vrf(_)) => Err(policy_error(error)),
	}
}

/// The ledger, or none while the registration of the installation is awaited. Without
/// the registration a reinstall could not find what the layer places on chain. A stack
/// that names no registry contract has nothing to wait for.
async fn read_ledger_once_registered(deps: &CoinageDeps) -> Result<Option<Snapshot>, DbError> {
	let contract = deps.registry_contract;
	let read = deps.store.read(move |conn| {
		let view = ledger::snapshot(conn)?;
		let Some(contract) = contract else { return Ok(Some(view)) };
		let Some(installation) = view.current_installation() else { return Ok(None) };
		let is_registered = is_registered(conn, &RegistryWrite { installation, contract })?;
		Ok(is_registered.then_some(view))
	});
	read.await
}
