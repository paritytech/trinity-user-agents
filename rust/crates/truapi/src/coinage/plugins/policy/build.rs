//! Builds the transactions of a batch side by side.

use std::{collections::HashMap, sync::Arc};

use futures::{StreamExt, channel::oneshot, stream};
use subxt::utils::H256;

use super::{ask_again, round::Round};
use crate::{
	Spawner,
	chain::{ExtrinsicBuildError, MortalExtrinsic},
	coinage::{
		CoinSecret, Exponent,
		assembly::{
			Assembler, AssemblyError, Funding, TokenHolder, Transaction, UnloadOrigin,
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
		let Self { record, tx, params, ring } = self;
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
		/// How many blocks the load is valid for.
		period: u32,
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
}

/// What the builds of one round share.
struct Workshop {
	assembler: Assembler,
	deps: Arc<CoinageDeps>,
	/// The best block, which the rings are read at.
	best: H256,
}

/// The answer for each of `builds`. A transaction that could not be built keeps
/// waiting, and is missing from the answers when nothing could be built.
pub async fn run_builds(
	builds: Vec<PlannedBuild>,
	round: &Round,
) -> HashMap<DurableTxId, Preparation> {
	if builds.is_empty() {
		return HashMap::new();
	}
	let workshop = match Workshop::open(round).await {
		Ok(workshop) => Arc::new(workshop),
		Err(error) => {
			tracing::warn!(%error, "the runtime for coinage transactions could not be read");
			return HashMap::new();
		},
	};
	let answers = stream::iter(builds)
		.map(|planned| workshop.clone().build_off_thread(planned, &round.deps.spawner))
		.buffer_unordered(MAX_PARALLEL_BUILDS);
	answers.collect().await
}

impl Workshop {
	/// What the builds of `round` share. Every transaction is born at the finalized
	/// block, so a reorganisation cannot drop the block that its validity window
	/// starts at.
	async fn open(round: &Round) -> Result<Self, ExtrinsicBuildError> {
		let (deps, birth) = (&round.deps, round.heads.finalized);
		let (keys, params) = (round.keys.clone(), round.params().clone());
		let (service, genesis) = (&deps.extrinsics, deps.people_genesis);
		let assembler = Assembler::with_birth_block(birth, service, genesis, keys, params).await?;
		Ok(Self { assembler, deps: deps.clone(), best: round.heads.best.hash })
	}

	/// The answer for `planned`, computed where it holds up no other task.
	async fn build_off_thread(
		self: Arc<Self>,
		planned: PlannedBuild,
		spawner: &Spawner,
	) -> (DurableTxId, Preparation) {
		let record = planned.record;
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
				Ok(Some(self.assembler.assemble_coin_spend(tx, secret).await?))
			},
			BuildSource::Load { funding, nonce, period } => {
				let load = self.assembler.assemble_load(tx, funding.clone(), *nonce, *period);
				Ok(load.await?)
			},
			BuildSource::Unload { ring, holder, token } => {
				Ok(Some(self.build_unload(tx, *ring, holder.clone(), *token).await?))
			},
		}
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
		Ok(self.assembler.assemble_unload(tx, &origin).await?)
	}

	/// The recycler ring `ring` of `exponent` at the best block.
	async fn read_ring(
		&self,
		exponent: Exponent,
		ring: u32,
	) -> Result<RingSnapshot, MembersReadError> {
		let deps = &self.deps;
		let collection = deps.recycler_collection(chain_exponent(exponent));
		let people = deps.people_genesis;
		deps.members.read_ring_snapshot(people, self.best, collection, ring).await
	}
}
