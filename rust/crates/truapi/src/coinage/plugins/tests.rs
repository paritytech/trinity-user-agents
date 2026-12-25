//! Tests of the policy and the oracle over a wallet and a chain that a test sets
//! the state of.

use core::sync::atomic::{AtomicU64, Ordering};
use std::{collections::HashMap, sync::Arc};

use futures::executor::block_on;
use subxt::utils::H256;

use super::{policy::CoinagePolicy, *};
use crate::{
	Spawner,
	chain::{MortalExtrinsic, extrinsic_service_serving},
	coinage::{
		Asset, Exponent, PeerCoin, PrivacyPolicy, PurseId,
		assembly::AssetKeys,
		chain::{AliasState, ChainCoin},
		ledger::{self, AssetKind, ReadOutcome, Subject},
		operation::{self, OpKey, OpKind, Retry},
		record_params::{Call, RecordParams, UnloadToken},
		registration::{Admission, RecordAssets},
		testing::{
			FakeChain, FixedSeed, LonePerson, NOW, PEOPLE_METADATA_BYTES, TestWallet, chain_params,
			peer_coin, reads_at_block_one, register_records, stack_run, unbuilt_engine,
		},
	},
	durable::{
		DeferredDurableTx, DurableTxId, PolicyParams, Preparation, SubmissionPlan,
		SubmissionPolicy, WaitCondition,
	},
	installation_registry::testing::CONTRACT,
	runtime::{
		load_vrf,
		membership::{MemberInclusion, RingState},
	},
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
	running: Running,
	person: Arc<LonePerson>,
}

impl Bench {
	fn new() -> Self {
		let wallet = TestWallet::new(PrivacyPolicy::fastest());
		wallet.register_installation();
		Self::over(wallet)
	}

	/// The plug-ins over `wallet`, after the start sequence.
	fn over(wallet: TestWallet) -> Self {
		let running = Running::new();
		running.open(open_state());
		Self {
			wallet,
			chain: Arc::default(),
			clock: Arc::new(AtomicU64::new(NOW)),
			running,
			person: Arc::default(),
		}
	}

	fn deps(&self) -> CoinageDeps {
		let clock = self.clock.clone();
		CoinageDeps {
			store: self.wallet.db.clone(),
			seed: Arc::new(FixedSeed),
			clock: Arc::new(move || clock.load(Ordering::SeqCst)),
			people: self.chain.clone(),
			members: self.chain.clone(),
			instance: 0,
			people_genesis: H256([0xab; 32]),
			stack_run: stack_run(),
			extrinsics: Arc::new(extrinsic_service_serving(PEOPLE_METADATA_BYTES, 0)),
			personhood: self.person.clone(),
			running: self.running.clone(),
			contract: Some(CONTRACT),
			spawner: Spawner::for_test(),
		}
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
		block_on(self.wallet.db.write(begin)).unwrap().unwrap();
	}

	/// Registers one waiting transaction with `params` as the operation `id`.
	fn register(&self, id: u8, assets: RecordAssets, params: RecordParams) -> DurableTxId {
		let engine = unbuilt_engine(self.wallet.db.clone());
		let admission = match assets.inputs.first() {
			Some(Asset::PeerCoin(_)) => Admission::Import,
			_ => Admission::Ordinary,
		};
		let records = vec![(assets, params.to_params())];
		register_records(&engine, &OpKey::own([id; 32]), admission, records).unwrap()[0]
	}

	/// A fresh coin that no block has shown.
	fn fresh_coin(&self, exponent: u8) -> Asset {
		let exponents = [Exponent::new(exponent).unwrap()];
		let allocate = move |tx: &rusqlite::Transaction<'_>| {
			ledger::allocate(tx, PurseId::MAIN, AssetKind::Coin, &exponents)
		};
		block_on(self.wallet.db.write(allocate)).unwrap()[0]
	}

	/// Stores `read` as what the last observed block showed for `asset`.
	fn observe(&self, asset: Asset, read: ReadOutcome) {
		let reads = reads_at_block_one(vec![(Subject::Asset(asset), read)]);
		let observe = move |tx: &rusqlite::Transaction<'_>| {
			ledger::record_observations(tx, &reads, NOW - 100, 255)
		};
		block_on(self.wallet.db.write(observe)).unwrap();
	}

	/// A claim of a peer's coin that waits until [`DEADLINE`], as the operation `id`.
	fn claim(&self, id: u8) -> (DurableTxId, PeerCoin) {
		let coin = peer_coin(id);
		let (stored, claim) = (coin.clone(), OpKey::own([id; 32]));
		let store =
			move |tx: &rusqlite::Transaction<'_>| ledger::store_peer_secrets(tx, &claim, &[stored]);
		block_on(self.wallet.db.write(store)).unwrap();
		let assets = RecordAssets {
			inputs: vec![Asset::PeerCoin(coin.account())],
			outputs: vec![self.fresh_coin(2)],
		};
		(self.register(id, assets, until_deadline(Call::Transfer)), coin)
	}

	/// Puts a coin of exponent 2 at `account`.
	fn put_coin(&self, account: [u8; 32], coin: ChainCoin) {
		self.chain.best_state.coins.lock().insert(account, coin);
	}

	/// An unload of a fresh entry in [`RING`] into a coin, as the operation `id`.
	fn unload(&self, id: u8) -> (DurableTxId, Asset) {
		let entry = self.wallet.entry(ENTRY_EXPONENT, RING);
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

	/// Sets the state of the alias of `entry` on chain.
	fn set_alias(&self, entry: Asset, state: AliasState) {
		self.chain
			.best_state
			.aliases
			.lock()
			.insert(asset_keys().alias(&entry).unwrap(), state);
	}

	/// The policy's answer for each of `records`, asked in one batch with the
	/// parameters they are registered with.
	fn answers(&self, records: &[DurableTxId]) -> Vec<Preparation> {
		self.answers_with_deps(self.deps(), records)
	}

	fn answers_with_deps(&self, deps: CoinageDeps, records: &[DurableTxId]) -> Vec<Preparation> {
		let batch: Vec<_> = records.iter().map(|record| self.waiting(*record)).collect();
		let policy = CoinagePolicy::new(Arc::new(deps));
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

/// The state that the start sequence opens the plug-ins with.
fn open_state() -> RunningState {
	RunningState { params: chain_params(), check_failed: false, funding: HashMap::new() }
}

fn until_deadline(call: Call) -> RecordParams {
	RecordParams::unbuilt(call, Retry::Until(DEADLINE))
}

fn asset_keys() -> AssetKeys {
	AssetKeys::new(FixedSeed.entropy().unwrap(), block_on(load_vrf()).unwrap())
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
	RecordParams::from_params(params).unwrap().token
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
