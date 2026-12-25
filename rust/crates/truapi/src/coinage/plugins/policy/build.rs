//! Builds the transactions of a batch side by side.

use std::{collections::HashMap, sync::Arc};

use futures::{StreamExt, channel::oneshot, stream};

use super::{ask_again, load::shorten_window_to_deadline, retries::Term, round::Round};
use crate::{
	Spawner,
	chain::{ExtrinsicBuildError, MortalExtrinsic, Mortality, MortalityError, StorageWatchError},
	coinage::{
		ChainParams, CoinSecret, Exponent,
		assembly::{
			Assembler, AssemblyError, AssetKeys, Funding, TokenHolder, Transaction, UnloadOrigin,
			chain_exponent,
		},
		ledger::TokenId,
		plugins::CoinageDeps,
		record_params::{RecordParams, UnloadToken},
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

/// A transaction whose inputs are all there.
pub struct PlannedBuild {
	/// Its record.
	pub record: DurableTxId,
	/// What it does.
	pub tx: Transaction,
	/// The parameters that are stored with the attempt.
	pub params: RecordParams,
	/// What authorizes it.
	pub source: BuildSource,
}

/// An unload whose entries are all there. It needs a free token to be built.
pub struct PlannedUnload {
	/// Its record.
	pub record: DurableTxId,
	/// What it does.
	pub tx: Transaction,
	/// The parameters that are stored with the attempt.
	pub params: RecordParams,
	/// The ring that holds its entries.
	pub ring: EntryRing,
	/// How long it may wait for a token.
	pub term: Term,
}

/// The ring of the entries of one unload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryRing {
	/// The denomination of the entries, which names the collection of the ring.
	pub exponent: Exponent,
	/// The ring's index.
	pub ring: u32,
}

impl PlannedUnload {
	/// The build of the unload with `token` of `holder`, which the attempt is stored
	/// with.
	pub fn pay_with_token(self, holder: TokenHolder, token: TokenId) -> PlannedBuild {
		let Self { record, tx, params, ring, .. } = self;
		let params = RecordParams { token: UnloadToken::Picked(token), ..params };
		PlannedBuild { record, tx, params, source: BuildSource::Unload { ring, holder, token } }
	}
}

/// What authorizes a transaction.
pub enum BuildSource {
	/// The coin that signs it.
	Coin(CoinSecret),
	/// The account that pays for a load.
	Load {
		/// Signs for the account.
		funding: Arc<dyn Funding>,
		/// The account's next nonce.
		nonce: u32,
		/// When the top-up ends, in Unix seconds. The load must not land later.
		deadline: Option<u64>,
	},
	/// A free token.
	Unload {
		/// The ring that holds the entries.
		ring: EntryRing,
		/// The person whose token it is.
		holder: TokenHolder,
		/// The token.
		token: TokenId,
	},
}

/// Why a transaction could not be built now.
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
enum BuildError {
	Assembly(AssemblyError),
	Ring(MembersReadError),
	Heads(StorageWatchError),
	Runtime(ExtrinsicBuildError),
	Era(MortalityError),
}

/// What the builds of one round share.
struct Workshop {
	deps: Arc<CoinageDeps>,
	keys: AssetKeys,
	params: ChainParams,
	/// No build starts after this time, in Unix seconds.
	last_start: u64,
}

/// The answer for each of `builds`. A transaction that could not be built keeps
/// waiting.
pub async fn run_builds(
	builds: Vec<PlannedBuild>,
	round: &Round,
) -> HashMap<DurableTxId, Preparation> {
	let workshop = Arc::new(Workshop::open(round));
	let answers = stream::iter(builds)
		.map(|planned| workshop.clone().build_off_thread(planned, &round.deps.spawner))
		.buffer_unordered(MAX_PARALLEL_BUILDS);
	answers.collect().await
}

impl Workshop {
	/// What the builds of `round` share, which start from now on.
	fn open(round: &Round) -> Self {
		let deps = round.deps.clone();
		let last_start = (deps.clock)().saturating_add(START_PERIOD);
		Self { deps, keys: round.keys.clone(), params: round.params().clone(), last_start }
	}

	/// The answer for `planned`, computed where it holds up no other task.
	async fn build_off_thread(
		self: Arc<Self>,
		planned: PlannedBuild,
		spawner: &Spawner,
	) -> (DurableTxId, Preparation) {
		let record = planned.record;
		if (self.deps.clock)() > self.last_start {
			return (record, ask_again());
		}
		let (sender, answer) = oneshot::channel();
		spawner.spawn_blocking(async move {
			// The receiver is gone when the engine was dropped meanwhile.
			let _ = sender.send(self.answer(planned).await);
		});
		(record, answer.await.unwrap_or_else(|_| ask_again()))
	}

	async fn answer(&self, planned: PlannedBuild) -> Preparation {
		match self.build(&planned).await {
			Ok(Some(extrinsic)) => {
				Preparation::Ready { extrinsic, params: Some(planned.params.to_params()) }
			},
			Ok(None) => {
				tracing::warn!(id = planned.record.0, "the payer of a top-up declined to sign");
				Preparation::GiveUp(GiveUpReason::default())
			},
			Err(error) => {
				tracing::warn!(id = planned.record.0, %error, "a coinage transaction is not built");
				ask_again()
			},
		}
	}

	/// The signed bytes of `planned`, or none when its payer declined to sign.
	async fn build(&self, planned: &PlannedBuild) -> Result<Option<MortalExtrinsic>, BuildError> {
		let tx = &planned.tx;
		match &planned.source {
			BuildSource::Coin(secret) => {
				let assembler = self.open_assembler(None).await?;
				Ok(Some(assembler.assemble_coin_spend(tx, secret).await?))
			},
			BuildSource::Load { funding, nonce, deadline } => {
				let assembler = self.open_assembler(*deadline).await?;
				Ok(assembler.assemble_load(tx, funding.clone(), *nonce).await?)
			},
			BuildSource::Unload { ring, holder, token } => {
				Ok(Some(self.build_unload(tx, *ring, holder.clone(), *token).await?))
			},
		}
	}

	/// An assembler whose transactions are valid from now on, and end before
	/// `deadline` if there is one.
	///
	/// They are born at the finalized block, so a reorganisation cannot drop the
	/// block that their validity window starts at. The proofs of an unload cover the
	/// window, so it has to be chosen before them. Each build chooses its own right
	/// before it, so that none loses time to the proofs of another.
	async fn open_assembler(&self, deadline: Option<u64>) -> Result<Assembler, BuildError> {
		let deps = &self.deps;
		let heads = deps.people.heads().await?;
		let mut window = self.params.validity_window(&heads);
		if let Some(deadline) = deadline {
			let block_time = self.params.config().block_time;
			window = shorten_window_to_deadline(window, deadline, (deps.clock)(), block_time);
		}
		let mortality = Mortality::new(heads.finalized, u64::from(window))?;
		let (service, genesis) = (&deps.extrinsics, deps.people_genesis);
		let (keys, params) = (self.keys.clone(), self.params.clone());
		Ok(Assembler::with_mortality(mortality, service, genesis, keys, params).await?)
	}

	/// The bytes of the unload `tx` of entries in `ring`, which `holder` pays for
	/// with `token`.
	async fn build_unload(
		&self,
		tx: &Transaction,
		ring: EntryRing,
		holder: TokenHolder,
		token: TokenId,
	) -> Result<MortalExtrinsic, BuildError> {
		let EntryRing { exponent, ring } = ring;
		let ring = self.read_ring(exponent, ring).await?;
		let origin = UnloadOrigin { ring, exponent, holder, token };
		let assembler = self.open_assembler(None).await?;
		Ok(assembler.assemble_unload(tx, &origin).await?)
	}

	/// The recycler ring `ring` of `exponent` at the current best block.
	async fn read_ring(&self, exponent: Exponent, ring: u32) -> Result<RingSnapshot, BuildError> {
		let deps = &self.deps;
		let best = deps.people.heads().await?.best.hash;
		let collection = deps.recycler_collection(chain_exponent(exponent));
		let people = deps.people_genesis;
		Ok(deps.members.read_ring_snapshot(people, best, collection, ring).await?)
	}
}
