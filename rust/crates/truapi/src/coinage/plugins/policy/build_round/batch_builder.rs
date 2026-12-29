//! Builds the transactions of a round side by side.

use std::{collections::HashMap, sync::Arc};

use futures::{StreamExt, channel::oneshot, stream};

use super::{
	BuildRound, ask_again,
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
	durable::{DurableTxId, GiveUpReason, Preparation},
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
		let answers = stream::iter(builds)
			.map(|planned| builder.clone().build_off_thread(planned))
			.buffer_unordered(MAX_PARALLEL_BUILDS);
		answers.collect().await
	}
}

impl BatchBuilder {
	/// The answer for `planned`, computed where it holds up no other task.
	async fn build_off_thread(
		self: Arc<Self>,
		planned: PlannedBuild,
	) -> (DurableTxId, Preparation) {
		let record = planned.record;
		if (self.deps.clock)() > self.last_start {
			return (record, ask_again());
		}
		let (sender, answer) = oneshot::channel();
		let builder = self.clone();
		self.deps.spawner.spawn_blocking(async move {
			// The receiver is gone when the engine was dropped meanwhile.
			let _ = sender.send(builder.answer(planned).await);
		});
		(record, answer.await.unwrap_or_else(|_| ask_again()))
	}

	async fn answer(&self, planned: PlannedBuild) -> Preparation {
		let id = planned.record.0;
		match self.build(&planned).await {
			Ok(Some(extrinsic)) => {
				Preparation::Ready { extrinsic, params: Some(planned.params.to_params()) }
			},
			Ok(None) => {
				tracing::warn!(id, "the payer of a top-up declined to sign");
				Preparation::GiveUp(GiveUpReason::default())
			},
			Err(error) => {
				tracing::warn!(id, %error, "a coinage transaction is not built");
				ask_again()
			},
		}
	}

	/// The signed bytes of `planned`, or none when its payer declined to sign.
	async fn build(&self, planned: &PlannedBuild) -> Result<Option<MortalExtrinsic>, BuildError> {
		let tx = &planned.tx;
		match &planned.authorization {
			Authorization::Coin(secret) => {
				let assembler = self.open_assembler(None).await?;
				Ok(Some(assembler.assemble_coin_spend(tx, secret).await?))
			},
			Authorization::Payer { funding, nonce, deadline } => {
				let assembler = self.open_assembler(*deadline).await?;
				Ok(assembler.assemble_load(tx, funding.clone(), *nonce).await?)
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
