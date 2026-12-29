//! Tests of the policy and the oracle over a wallet and a chain that a test sets
//! the state of.

use core::sync::atomic::{AtomicU64, Ordering};
use std::{collections::HashMap, sync::Arc};

use futures::executor::block_on;

use super::{submission_policy::CoinageSubmissionPolicy, *};
use crate::{
	Spawner,
	chain::{MortalExtrinsic, extrinsic_service_serving},
	coinage::{
		Asset, Exponent, PeerCoin, PrivacyPolicy, PurseId,
		assembly::AssetKeys,
		chain::{AliasState, ChainCoin, RecyclerRing},
		ledger::{self, AssetKind, CoinRead, EntryRead},
		operation::{self, OpKey, OpKind, Retry},
		record_params::{Call, RecordParams, UnloadToken},
		registration::{Admission, RecordAssets},
		testing::{
			FakeChain, FixedSeed, LonePerson, NOW, PEOPLE_METADATA_BYTES, TestWallet,
			allocate_asset, chain_params, observe_coin, observe_entry, peer_coin, people_chain,
			register_records, stack_run, unbuilt_engine,
		},
		tokens::ChainQuotaSource,
	},
	durable::{
		DeferredDurableTx, DurableTxId, PolicyParams, Preparation, SubmissionPlan,
		SubmissionPolicy, WaitCondition,
	},
	installation_registry::testing::CONTRACT,
	runtime::membership::{MemberInclusion, RingState},
};

mod completion;
mod loads;
mod submission;
mod unloads;

/// The deadline of the transactions here.
const DEADLINE: u64 = NOW + 600;

/// The ring that the entries of a [`Bench`] are in.
const RING: u32 = 7;

/// The exponent of the entries of a [`Bench`].
const ENTRY_EXPONENT: u8 = 3;

/// A registered wallet, its chain and the plug-ins over both, at a clock the test
/// moves.
struct Bench {
	wallet: TestWallet,
	chain: Arc<FakeChain>,
	clock: Arc<AtomicU64>,
	layer_state: SharedLayerState,
	person: Arc<LonePerson>,
}

impl Bench {
	fn new() -> Self {
		let wallet = TestWallet::new(PrivacyPolicy::fastest());
		wallet.register_installation();
		Self::over(wallet)
	}

	/// The plug-ins over `wallet`, after the layer has started. A ring holds the person.
	fn over(wallet: TestWallet) -> Self {
		let layer_state = SharedLayerState::new();
		layer_state.open(started_layer());
		let (chain, person) = (Arc::<FakeChain>::default(), Arc::<LonePerson>::default());
		person.join(&chain);
		let clock = Arc::new(AtomicU64::new(NOW));
		Self { wallet, chain, clock, layer_state, person }
	}

	fn deps(&self) -> CoinageDeps {
		self.deps_with_person(self.person.clone())
	}

	/// The same, when `personhood` pays for the unloads.
	fn deps_with_person(&self, personhood: Arc<dyn PersonhoodSource>) -> CoinageDeps {
		let clock = self.clock.clone();
		let quota_source = self.quota_source(personhood.clone());
		CoinageDeps {
			store: self.wallet.db.clone(),
			seed: Arc::new(FixedSeed),
			clock: Arc::new(move || clock.load(Ordering::SeqCst)),
			people: people_chain(&self.chain),
			stack_run: stack_run(),
			extrinsics: Arc::new(extrinsic_service_serving(PEOPLE_METADATA_BYTES, 0)),
			personhood,
			quota_tracker: Arc::new(UnloadQuotaTracker::new(Arc::new(quota_source))),
			layer_state: self.layer_state.clone(),
			registry_contract: Some(CONTRACT),
			spawner: Spawner::for_test(),
		}
	}

	fn quota_source(&self, personhood: Arc<dyn PersonhoodSource>) -> ChainQuotaSource {
		let page_size = chain_params().config().ring_page_size;
		ChainQuotaSource::new(people_chain(&self.chain), personhood, page_size)
	}

	/// Moves the clock of the device, and the chain with it.
	fn set_clock(&self, now: u64) {
		self.clock.store(now, Ordering::SeqCst);
		*self.chain.time.lock() = Some(now);
	}

	/// Begins the operation `id`, which [`Self::register`] registers records of.
	fn begin(&self, id: u8, kind: OpKind) {
		let begin = move |tx: &rusqlite::Transaction<'_>| {
			operation::begin(tx, &OpKey::own([id; 32]), kind, &[])
		};
		block_on(self.wallet.db.write_interactive(begin)).unwrap();
	}

	/// Registers one waiting transaction with `params` as the operation `id`.
	fn register(&self, id: u8, assets: RecordAssets, params: RecordParams) -> DurableTxId {
		let engine = unbuilt_engine(self.wallet.db.clone());
		let records = vec![(assets, params.to_params())];
		let operation = OpKey::own([id; 32]);
		register_records(&engine, &operation, Admission::Ordinary, records).unwrap()[0]
	}

	/// A fresh coin that no block has shown.
	fn fresh_coin(&self, exponent: u8) -> Asset {
		allocate_asset(&self.wallet.db, AssetKind::Coin, exponent)
	}

	/// Stores `read` as what the last observed block showed for `coin`.
	fn observe_coin(&self, coin: Asset, read: CoinRead) {
		observe_coin(&self.wallet.db, coin, read, NOW - 100);
	}

	/// Stores `read` as what the last observed block showed for `entry`.
	fn observe_entry(&self, entry: Asset, read: EntryRead) {
		observe_entry(&self.wallet.db, entry, read, NOW - 100);
	}

	/// A claim of a peer's coin that waits until [`DEADLINE`], as the operation `id`.
	fn claim(&self, id: u8) -> (DurableTxId, PeerCoin) {
		self.claim_into(id, self.fresh_coin(2))
	}

	/// The same claim, which creates `output`.
	fn claim_into(&self, id: u8, output: Asset) -> (DurableTxId, PeerCoin) {
		let coin = peer_coin(id);
		let (stored, claim) = (coin.clone(), OpKey::own([id; 32]));
		let store =
			move |tx: &rusqlite::Transaction<'_>| ledger::store_peer_secrets(tx, &claim, &[stored]);
		block_on(self.wallet.db.write(store)).unwrap();
		let assets =
			RecordAssets { inputs: vec![Asset::PeerCoin(coin.account())], outputs: vec![output] };
		(self.register(id, assets, until_deadline(Call::Transfer)), coin)
	}

	/// Puts a coin of exponent 2 at `account`.
	fn put_coin(&self, account: [u8; 32], coin: ChainCoin) {
		self.chain.best_state.coins.lock().insert(account, coin);
	}

	/// An unload of a fresh entry in [`RING`] into a coin, as the operation `id`.
	fn unload(&self, id: u8) -> (DurableTxId, Asset) {
		let entry = self.wallet.add_entry(ENTRY_EXPONENT, RING);
		self.set_inclusion(entry, in_ring(RING, u32::from(id)));
		let outputs = vec![self.fresh_coin(ENTRY_EXPONENT)];
		let assets = RecordAssets { inputs: vec![entry], outputs };
		(self.register(id, assets, until_deadline(Call::UnloadToCoins)), entry)
	}

	/// Sets whether and where the key of `entry` is in a ring on chain.
	fn set_inclusion(&self, entry: Asset, inclusion: MemberInclusion) {
		let member = asset_keys().member(&entry).unwrap();
		self.chain
			.best_state
			.members
			.lock()
			.insert(member, (ENTRY_EXPONENT as i8, inclusion));
	}

	/// Sets the state of the alias of `entry` in [`RING`] on chain.
	fn set_alias(&self, entry: Asset, state: AliasState) {
		let alias = asset_keys().alias(&entry).unwrap();
		let ring = RecyclerRing { exponent: Exponent::new(ENTRY_EXPONENT).unwrap(), index: RING };
		self.chain.best_state.aliases.lock().insert((ring, alias), state);
	}

	/// The policy's answer for each of `records`, asked in one batch with the
	/// parameters they are registered with.
	fn answers(&self, records: &[DurableTxId]) -> Vec<Preparation> {
		self.answers_with_deps(self.deps(), records)
	}

	fn answers_with_deps(&self, deps: CoinageDeps, records: &[DurableTxId]) -> Vec<Preparation> {
		self.answers_of(&CoinageSubmissionPolicy::new(Arc::new(deps), TOKEN_READ_LIMIT), records)
	}

	fn answers_of(
		&self,
		policy: &CoinageSubmissionPolicy,
		records: &[DurableTxId],
	) -> Vec<Preparation> {
		let batch: Vec<_> = records.iter().map(|record| self.waiting(*record)).collect();
		let mut answers = block_on(policy.prepare(&batch)).unwrap();
		let answer = |record| answers.remove(record).expect("every record gets an answer");
		records.iter().map(answer).collect()
	}

	fn answer(&self, record: DurableTxId) -> Preparation {
		self.answers(&[record]).remove(0)
	}

	fn waiting(&self, record: DurableTxId) -> DeferredDurableTx {
		let view = self.wallet.view();
		let facts = view.registrations().record(record).unwrap();
		DeferredDurableTx {
			id: record,
			domain: coinage_domain(),
			group: None,
			plan: facts.state.plan.clone().unwrap(),
			attempts: 0,
			dependencies: Vec::new(),
		}
	}
}

/// What a layer shares that has just started.
fn started_layer() -> LayerState {
	LayerState { params: chain_params(), check_failed: false, top_up_signers: HashMap::new() }
}

fn until_deadline(call: Call) -> RecordParams {
	RecordParams::unbuilt(call, Retry::Until(DEADLINE))
}

fn asset_keys() -> AssetKeys {
	block_on(AssetKeys::load(&FixedSeed)).unwrap()
}

/// A free coin of exponent 2 of the layer's instance.
fn chain_coin() -> ChainCoin {
	ChainCoin { instance: 0, value: 2, age: 0, locked_until: None }
}

/// A key at `position` of ring `ring_index`, whose root includes it.
fn in_ring(ring_index: u32, position: u32) -> MemberInclusion {
	let ring =
		RingState { ring_index, revision: 1, members: 10, included: 10, immutable_since: None };
	MemberInclusion::Included { page: 0, position, ring }
}

/// The token that the attempt `answer` was built with.
fn picked_token(answer: &Preparation) -> UnloadToken {
	let Preparation::Ready { params: Some(params), .. } = answer else {
		panic!("the unload is built: {answer:?}")
	};
	RecordParams::from_params(params).unwrap().token()
}

fn is_built(answer: &Preparation) -> bool {
	matches!(answer, Preparation::Ready { .. })
}

fn attempt(answer: &Preparation) -> &MortalExtrinsic {
	match answer {
		Preparation::Ready { extrinsic, .. } => extrinsic,
		other => panic!("the transaction is built: {other:?}"),
	}
}

fn is_given_up(answer: &Preparation) -> bool {
	matches!(answer, Preparation::GiveUp(_))
}

fn waits_for(tag: CoinageWaitTag) -> Preparation {
	Preparation::Wait(WaitCondition::Tag(tag.into()))
}

fn asks_again() -> Preparation {
	Preparation::Wait(WaitCondition::AskAgain)
}

/// A spawner that runs one build after the other, and calls `before_build` before
/// each.
fn spawner_calling(before_build: impl Fn() + Send + Sync + 'static) -> Spawner {
	let before_build = Arc::new(before_build);
	Spawner::with_test_scheduler(move |task| {
		let before_build = before_build.clone();
		let build = std::thread::spawn(move || {
			before_build();
			block_on(task);
		});
		build.join().expect("the build does not panic");
	})
}
