//! Builds the transactions of a round side by side.

use std::{collections::HashMap, sync::Arc};

use futures::{StreamExt, channel::oneshot, stream};

use super::{
	BuildRound, ask_again,
	decision::{EndReason, end_transaction},
	planned::{Authorization, PlannedBuild},
};
use crate::{
	chain::{ExtrinsicBuildError, MortalExtrinsic, Mortality, MortalityError, StorageWatchError},
	coinage::{
		ChainParams,
		assembly::{Assembler, AssemblyError, AssetKeys, UnloadOrigin},
		chain::RecyclerRing,
		plugins::CoinageDeps,
	},
	durable::{DurableTxId, Preparation},
	runtime::membership::{MembersReadError, RingSnapshot},
};

/// The most builds that run at the same time. Each proof of an unload keeps one
/// core busy, and a phone has few of them.
const MAX_PARALLEL_BUILDS: usize = 4;

/// How long a round starts builds, in seconds. The engine sends the results of a
/// round together, so the first one waits for the last. This and the proofs of the
/// last build have to fit into one validity window.
const START_PERIOD: u64 = 30;

/// Builds the transactions of one round.
struct BatchBuilder {
	deps: Arc<CoinageDeps>,
	keys: AssetKeys,
	params: ChainParams,
	/// No build starts after this time, in Unix seconds.
	last_start: u64,
}

/// What became of one build.
enum BuildOutcome {
	/// The attempt.
	Built(Preparation),
	/// The payer of a top-up does not want to sign.
	PayerDeclined,
	/// It is not built in this round.
	NotNow,
}

/// Why a transaction could not be built now.
#[must_use]
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
enum BuildError {
	Assembly(AssemblyError),
	Ring(MembersReadError),
	Heads(StorageWatchError),
	Runtime(ExtrinsicBuildError),
	Era(MortalityError),
}

impl BuildRound {
	/// The answer for each of `builds`. A transaction that could not be built keeps
	/// waiting.
	pub async fn run_builds(&self, builds: Vec<PlannedBuild>) -> HashMap<DurableTxId, Preparation> {
		let builder = Arc::new(BatchBuilder {
			deps: self.deps.clone(),
			keys: self.keys.clone(),
			params: self.params().clone(),
			last_start: (self.deps.clock)().saturating_add(START_PERIOD),
		});
		let outcomes = stream::iter(builds)
			.map(|planned| builder.clone().build_off_thread(planned))
			.buffer_unordered(MAX_PARALLEL_BUILDS);
		outcomes
			.map(|(record, outcome)| (record, self.answer(record, outcome)))
			.collect()
			.await
	}

	fn answer(&self, record: DurableTxId, outcome: BuildOutcome) -> Preparation {
		match outcome {
			BuildOutcome::Built(attempt) => attempt,
			BuildOutcome::PayerDeclined => {
				end_transaction(record, EndReason::PayerDeclined, &self.view)
			},
			BuildOutcome::NotNow => ask_again(),
		}
	}
}

impl BatchBuilder {
	/// Builds `planned` where that holds up no other task.
	async fn build_off_thread(
		self: Arc<Self>,
		planned: PlannedBuild,
	) -> (DurableTxId, BuildOutcome) {
		let record = planned.record;
		if (self.deps.clock)() > self.last_start {
			return (record, BuildOutcome::NotNow);
		}
		let (sender, outcome) = oneshot::channel();
		let builder = self.clone();
		self.deps.spawner.spawn_blocking(async move {
			// The receiver is gone when the engine was dropped meanwhile.
			let _ = sender.send(builder.build(planned).await);
		});
		(record, outcome.await.unwrap_or(BuildOutcome::NotNow))
	}

	async fn build(&self, planned: PlannedBuild) -> BuildOutcome {
		match self.assemble(&planned).await {
			Ok(Some(extrinsic)) => {
				let params = Some(planned.params.to_params());
				BuildOutcome::Built(Preparation::Ready { extrinsic, params })
			},
			Ok(None) => BuildOutcome::PayerDeclined,
			Err(error) => {
				let id = planned.record.0;
				tracing::warn!(id, %error, "a coinage transaction is not built");
				BuildOutcome::NotNow
			},
		}
	}

	/// The signed bytes of `planned`, or none when its payer declined to sign.
	async fn assemble(
		&self,
		planned: &PlannedBuild,
	) -> Result<Option<MortalExtrinsic>, BuildError> {
		let tx = &planned.tx;
		match &planned.authorization {
			Authorization::Coin(secret) => {
				let assembler = self.open_assembler(None).await?;
				Ok(Some(assembler.assemble_coin_spend(tx, secret).await?))
			},
			Authorization::Payer { signer, nonce, deadline } => {
				let assembler = self.open_assembler(*deadline).await?;
				Ok(assembler.assemble_load(tx, signer.clone(), *nonce).await?)
			},
			Authorization::Token { ring, holder, token } => {
				let origin = UnloadOrigin {
					ring: self.read_ring(*ring).await?,
					exponent: ring.exponent,
					holder: holder.clone(),
					token: *token,
				};
				let assembler = self.open_assembler(None).await?;
				Ok(Some(assembler.assemble_unload(tx, &origin).await?))
			},
		}
	}

	/// An assembler whose transactions are valid from now on. With a `deadline` they end
	/// before it.
	///
	/// They are born at the finalized block, so a reorganisation cannot drop the block that
	/// their validity window starts at. The proofs of an unload cover the window, so it has
	/// to be chosen before them. Each build chooses its own right before it, so that none
	/// loses time to the proofs of another.
	async fn open_assembler(&self, deadline: Option<u64>) -> Result<Assembler, BuildError> {
		let deps = &self.deps;
		let heads = deps.people.coinage.heads().await?;
		let window = match deadline {
			Some(deadline) => self.params.validity_window_before(deadline, &heads, (deps.clock)()),
			None => self.params.validity_window(&heads),
		};
		let mortality = Mortality::new(heads.finalized, u64::from(window))?;
		let (keys, params) = (self.keys.clone(), self.params.clone());
		let genesis = deps.people.genesis;
		Ok(Assembler::new(mortality, &deps.extrinsics, genesis, keys, params).await?)
	}

	/// The keys of `ring` at the current best block.
	async fn read_ring(&self, ring: RecyclerRing) -> Result<RingSnapshot, BuildError> {
		let people = &self.deps.people;
		let best = people.coinage.heads().await?.best.hash;
		Ok(people.read_recycler_ring(best, ring).await?)
	}
}
