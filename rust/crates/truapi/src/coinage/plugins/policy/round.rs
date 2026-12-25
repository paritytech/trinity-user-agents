//! [`Round`]: what the policy reads once for a batch.

use std::sync::Arc;

use super::{
	policy_error,
	retries::{ChainClock, Term, waiting_term},
};
use crate::{
	chain::Heads,
	coinage::{
		ChainParams, Snapshot,
		assembly::AssetKeys,
		ledger::{self, highest_finalized},
		operation::Retry,
		plugins::{CoinageDeps, RunningState},
		registration::RecordFacts,
	},
	durable::PolicyError,
	installation_registry::is_registered,
	runtime::load_vrf,
	store::DbError,
};

/// The state that every transaction of a batch is decided and built in.
///
/// The ledger is read before the heads, so the heads are never older than a
/// final result the ledger holds.
pub struct Round {
	/// What the policy runs on.
	pub deps: Arc<CoinageDeps>,
	/// The ledger.
	pub view: Snapshot,
	/// The finalized and the best block.
	pub heads: Heads,
	/// What the layer shares with the plug-ins.
	pub running: RunningState,
	/// The keys of the layer's own coins and entries.
	pub keys: AssetKeys,
	/// The current time, in Unix seconds.
	pub now: u64,
	/// The time of the best block in Unix seconds, or `now` if that is earlier. A
	/// deadline that has passed by then had passed when the block was built, so
	/// what the block shows as absent did not come in time. Neither a node that is
	/// behind nor a clock that is ahead can end a transaction too early.
	pub proven_time: u64,
}

/// What a round reads from the store, in one state.
struct StoredState {
	view: Snapshot,
	highest_finalized: u32,
	/// Whether nothing waits for the registration of the installation any more.
	may_build: bool,
}

impl Round {
	/// Reads the state now. None while nothing may be built: before the layer has
	/// started, while the runtime check fails or the seed is unavailable, before
	/// the installation is registered, and on a node that is behind.
	pub async fn open(deps: &Arc<CoinageDeps>) -> Result<Option<Self>, PolicyError> {
		let Some(running) = deps.running.state().filter(|state| !state.check_failed) else {
			return Ok(None);
		};
		let Some(entropy) = deps.seed.entropy() else { return Ok(None) };
		let stored = read_stored_state(deps).await.map_err(policy_error)?;
		let now = (deps.clock)();
		let heads = deps.people.heads().await.map_err(policy_error)?;
		if !stored.may_build || is_node_behind(&heads, stored.highest_finalized) {
			return Ok(None);
		}
		let block_time = deps.people.time_at(heads.best.hash).await.map_err(policy_error)?;
		let proven_time = now.min(block_time);
		let vrf = load_vrf().await.map_err(policy_error)?;
		let (deps, keys) = (deps.clone(), AssetKeys::new(entropy, vrf));
		Ok(Some(Self { deps, view: stored.view, heads, running, keys, now, proven_time }))
	}

	/// The parameters of the last runtime check that passed.
	pub fn params(&self) -> &ChainParams {
		&self.running.params
	}

	/// How long the waiting transaction `facts` may wait for its inputs.
	pub fn waiting_term(&self, retry: Retry, facts: &RecordFacts) -> Term {
		let clock = ChainClock {
			now: self.now,
			finalized: self.heads.finalized.number,
			block_time: self.params().config().block_time,
		};
		waiting_term(retry, facts, &self.view, clock)
	}
}

/// Whether the best block of the node is below the highest finalized block that
/// the layer has seen. The node still syncs then, and nothing it shows as absent
/// is evidence.
fn is_node_behind(heads: &Heads, highest_finalized: u32) -> bool {
	let is_behind = heads.best.number < u64::from(highest_finalized);
	if is_behind {
		let best = heads.best.number;
		tracing::warn!(best, highest_finalized, "the node is behind, so no coinage is built");
	}
	is_behind
}

async fn read_stored_state(deps: &CoinageDeps) -> Result<StoredState, DbError> {
	let (contract, run) = (deps.contract, deps.stack_run.clone());
	let read = deps.store.read(move |conn| {
		// One transaction, so that all three come from the same state.
		let conn = conn.unchecked_transaction()?;
		let view = ledger::snapshot(&conn)?;
		let may_build = match (contract, view.current_installation()) {
			(None, _) => true,
			(Some(_), None) => false,
			(Some(contract), Some(id)) => is_registered(&conn, id, contract)?,
		};
		Ok(StoredState { view, highest_finalized: highest_finalized(&conn, &run)?, may_build })
	});
	read.await
}
