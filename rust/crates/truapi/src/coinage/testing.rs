//! Fixtures shared by the coinage layer's tests.

mod plugin_doubles;

pub use plugin_doubles::{
	ENTROPY, FINALIZED_HASH, FakeChain, FixedSeed, LonePerson, NoPerson, PERSON_RING, people_chain,
	person_ring,
};

use core::iter;
use std::{
	collections::{BTreeSet, HashMap, VecDeque},
	sync::{Arc, Mutex},
};

use frame_metadata::{
	RuntimeMetadata, RuntimeMetadataPrefixed,
	v16::{PalletMetadata, RuntimeMetadataV16},
};
use futures::executor::block_on;
use parity_scale_codec::{Decode, Encode};
use scale_info::form::PortableForm;
use subxt::{Metadata, constants::Address, utils::H256};

use super::{
	Asset, ChainConfig, ChainParams, CoinSecret, Exponent, PeerCoin, PrivacyPolicy, PurseId,
	Snapshot,
	chain::PALLET,
	ledger::{
		AssetKind, BlockReads, CoinOnChain, CoinRead, EntryOnChain, EntryRead, ReadFailed,
		allocate, record_observations, set_policy, snapshot,
	},
	operation::OpKey,
	params::{InstanceRecord, validate},
	registration::{Admission, RecordAssets, RegisterError, coinage_domain, register},
	tokens::{
		MemberTokens, PersonhoodRing, UnloadQuota, UnloadQuotaSource, UnloadQuotaTracker,
		token_period_number,
	},
};
pub use crate::durable::set_status;
use crate::{
	chain::HashAndNumber,
	durable::{
		DeferredDurableTx, DeferredSubmission, DurableRegistry, DurableRequest, DurableTxEngine,
		DurableTxEntry, DurableTxId, PolicyError, PolicyParams, Preparation, RegistrationError,
		SubmissionPolicy, Unobservable, VerdictFailureKind, WaitCondition,
	},
	installation::{InstallationId, load_or_create_installation},
	installation_registry::{
		store_write,
		testing::{FakeRegistryCallBuilder, Funds, registry_engine, registry_write, stored_writes},
	},
	nft::TestInstallation,
	platform::StackRun,
	runtime::personhood::PersonhoodCollection,
	store::{Db, open_memory_core_db},
	test_support::test_run,
};

/// Metadata of the Paseo Next People chain, which runs the coinage pallet.
pub const PEOPLE_METADATA_BYTES: &[u8] =
	include_bytes!("../../tests/fixtures/paseo-next-v2-metadata-v16.scale");

/// [`PEOPLE_METADATA_BYTES`], decoded.
pub fn people_metadata() -> Metadata {
	decode_metadata(PEOPLE_METADATA_BYTES)
}

/// The metadata that `bytes` hold.
pub fn decode_metadata(bytes: &[u8]) -> Metadata {
	Metadata::try_from(decode_prefixed(bytes)).expect("the metadata fixture is subxt metadata")
}

fn decode_prefixed(bytes: &[u8]) -> RuntimeMetadataPrefixed {
	RuntimeMetadataPrefixed::decode(&mut &bytes[..]).expect("the metadata fixture decodes")
}

/// [`people_metadata`] after `change`, for a runtime that differs from the shipped
/// one.
pub fn changed_people_metadata(change: impl FnOnce(&mut RuntimeMetadataV16)) -> Metadata {
	let mut prefixed = decode_prefixed(PEOPLE_METADATA_BYTES);
	let RuntimeMetadata::V16(runtime) = &mut prefixed.1 else {
		panic!("the People fixture is metadata V16");
	};
	change(runtime);
	Metadata::try_from(prefixed).expect("the changed metadata is subxt metadata")
}

/// [`people_metadata`] with `value` as the coinage pallet's constant at `address`.
pub fn people_metadata_with_constant<Constant: Address>(
	address: Constant,
	value: impl Encode,
) -> Metadata {
	changed_people_metadata(|runtime| {
		let mut constants = coinage_pallet(runtime).constants.iter_mut();
		let constant = constants.find(|constant| constant.name == address.constant_name());
		constant.expect("the pallet has the constant").value = value.encode();
	})
}

/// The coinage pallet of `runtime`.
pub fn coinage_pallet(runtime: &mut RuntimeMetadataV16) -> &mut PalletMetadata<PortableForm> {
	let mut pallets = runtime.pallets.iter_mut();
	pallets
		.find(|pallet| pallet.name == PALLET)
		.expect("the runtime has the coinage pallet")
}

/// The shipped configuration of a test network, such as Paseo Next.
pub fn chain_config() -> ChainConfig {
	let test_network = H256::zero();
	ChainConfig::shipped(0, test_network)
}

/// The record of the instance [`chain_config`] names.
pub fn instance_record() -> InstanceRecord {
	InstanceRecord { asset_unit: 10_000 }
}

/// The extension pipeline of the People fixture that carries the coinage
/// origins, as a host maps it.
pub const PEOPLE_EXTENSION_VERSION: Option<u8> = Some(0);

/// Parameters validated from the People fixture with [`chain_config`] and a
/// maximum coin age of 16.
pub fn chain_params() -> ChainParams {
	validate(
		&people_metadata(),
		Some(&instance_record()),
		Some(16),
		PEOPLE_EXTENSION_VERSION,
		chain_config(),
	)
	.expect("the People fixture serves the layer")
}

/// The installation that [`store_with_policy`] allocates under.
pub const INSTALLATION: InstallationId = InstallationId([9; 32]);

/// The run of the stack that tests observe their chain in.
pub fn stack_run() -> StackRun {
	test_run([0xcc; 32])
}

/// A coin that a peer handed over, whose key comes from `seed`.
pub fn peer_coin(seed: u8) -> PeerCoin {
	let seed = schnorrkel::MiniSecretKey::from_bytes(&[seed; 32]).expect("32 bytes are a seed");
	let key = seed.expand(schnorrkel::ExpansionMode::Ed25519);
	PeerCoin::try_from(CoinSecret::from(key.to_bytes())).expect("an expanded key is canonical")
}

/// A new store that names [`INSTALLATION`] and in which the user has chosen
/// `policy`.
pub fn store_with_policy(policy: PrivacyPolicy) -> Db {
	let db = open_memory_core_db();
	let written = db.write(move |tx| {
		load_or_create_installation(tx, INSTALLATION, 0)?;
		set_policy(tx, &policy)
	});
	block_on(written).expect("the store is writable");
	db
}

/// A durability engine over `db` that serves the coinage domain and never
/// builds or decides anything, so records keep the status a test writes.
pub fn unbuilt_engine(db: Db) -> Arc<DurableTxEngine> {
	let registry = DurableRegistry::new().with_domain(
		coinage_domain(),
		H256::zero(),
		Arc::new(Unobservable),
		Arc::new(NeverBuilds),
	);
	crate::durable::engine_on(db, registry)
}

/// A policy that leaves every record waiting to be built.
struct NeverBuilds;

#[async_trait::async_trait]
impl SubmissionPolicy for NeverBuilds {
	fn can_retry(&self, _: &DurableTxEntry, _: &PolicyParams, _: VerdictFailureKind) -> bool {
		false
	}

	async fn prepare(
		&self,
		batch: &[DeferredDurableTx],
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError> {
		let ask_again =
			|waiting: &DeferredDurableTx| (waiting.id, Preparation::Wait(WaitCondition::AskAgain));
		Ok(batch.iter().map(ask_again).collect())
	}
}

/// Registers one record per entry of `rows` under `operation`, with empty policy
/// parameters, and returns their identities.
pub fn register_rows(
	engine: &Arc<DurableTxEngine>,
	operation: &OpKey,
	admission: Admission,
	rows: Vec<RecordAssets>,
) -> Result<Vec<DurableTxId>, RegisterError> {
	let records = rows.into_iter().map(|rows| (rows, PolicyParams(Vec::new()))).collect();
	register_records(engine, operation, admission, records)
}

/// Registers one record with `rows` as the operation `id` and writes its
/// `status`, and `failure` when it failed.
pub fn register_with_status(
	db: &Db,
	id: u8,
	rows: RecordAssets,
	status: &'static str,
	failure: Option<&'static str>,
) -> DurableTxId {
	let engine = unbuilt_engine(db.clone());
	let operation = OpKey { scope: b"test".to_vec(), id: [id; 32] };
	let record = register_rows(&engine, &operation, Admission::Ordinary, vec![rows])
		.expect("the rows are free")[0];
	set_status(db, record, status, failure);
	record
}

/// Registers one record per entry of `records` under `operation`, writing the
/// rows in the registration callback, and returns their identities.
pub fn register_records(
	engine: &Arc<DurableTxEngine>,
	operation: &OpKey,
	admission: Admission,
	records: Vec<(RecordAssets, PolicyParams)>,
) -> Result<Vec<DurableTxId>, RegisterError> {
	let (rows, params): (Vec<RecordAssets>, Vec<PolicyParams>) = records.into_iter().unzip();
	let request =
		DurableRequest::deferred_in(coinage_domain(), Some(operation.group()), move |_| {
			Ok(params.into_iter().map(DeferredSubmission::independent).collect())
		});
	let operation = operation.clone();
	let registered = block_on(engine.execute_with(request, move |tx, ids| {
		let records: Vec<_> = ids.iter().copied().zip(rows).collect();
		register(tx, &coinage_domain(), &operation, admission, &records)
	}));
	match registered {
		Ok((ids, ())) => Ok(ids),
		Err(RegistrationError::Hook(error)) => Err(error),
		Err(other) => panic!("the registration did not run: {other}"),
	}
}

/// The time tests start operations at, in Unix seconds.
pub const NOW: u64 = 1_000_000;

/// A store the layer can start on, and helpers to hold assets in its main purse. Each
/// asset was observed a little before [`NOW`].
pub struct TestWallet {
	/// The store.
	pub db: Db,
}

impl TestWallet {
	/// An empty wallet with the given policy.
	pub fn new(policy: PrivacyPolicy) -> Self {
		Self { db: store_with_policy(policy) }
	}

	/// Records that [`INSTALLATION`] is registered for good in the contract that
	/// `installation_registry::testing` names.
	pub fn register_installation(&self) {
		let host = Arc::new(TestInstallation::active(INSTALLATION));
		let writer = FakeRegistryCallBuilder::with_funds(Funds::Unreadable);
		let engine = registry_engine(self.db.clone(), writer, host);
		let write = registry_write(INSTALLATION);
		block_on(store_write(&engine, write, None)).expect("the write is stored once");
		set_status(&self.db, stored_writes(&self.db, write)[0].id, "FINALIZED_SUCCESS", None);
	}

	/// A coin that can be spent.
	pub fn add_coin(&self, exponent: u8) -> Asset {
		hold_coin(&self.db, exponent, present_coin(exponent, 0, None), NOW - 100)
	}

	/// An entry in `ring`, whose root includes its key.
	pub fn add_entry(&self, exponent: u8, ring: u32) -> Asset {
		hold_entry(&self.db, exponent, EntryRead::Included(entry_in_ring(ring)), NOW - 100)
	}

	/// The committed state.
	pub fn view(&self) -> Snapshot {
		view(&self.db)
	}
}

/// The quota of a member of People with `allowance` tokens a period, none of them used.
pub fn unused_quota(allowance: u32) -> UnloadQuota {
	quota_with_used(PersonhoodCollection::People, allowance, iter::empty())
}

/// The quota in period 3 of a member of `collection` with `allowance` tokens, of which
/// the chain shows those in `used_slots` as used.
pub fn quota_with_used(
	collection: PersonhoodCollection,
	allowance: u32,
	used_slots: impl IntoIterator<Item = u32>,
) -> UnloadQuota {
	let used_slots = used_slots.into_iter().collect();
	let ring = PersonhoodRing { collection, index: 0 };
	UnloadQuota::of_member(3, MemberTokens::new(ring, allowance, used_slots))
}

/// The quota in period 3 of a user that no personhood ring holds.
pub fn quota_without_membership() -> UnloadQuota {
	UnloadQuota::without_membership(3)
}

/// The quota at `now` of a member of People who has `free` tokens and has used none.
pub fn quota_at(now: u64, free: u32) -> UnloadQuota {
	let period = token_period_number(now, &chain_params());
	UnloadQuota::of_member(period, MemberTokens::new(PERSON_RING, free, BTreeSet::new()))
}

/// A tracker that knows `quota`, and then reads `answers`. A read that is not scripted
/// panics.
pub fn tracker_knowing(
	quota: Option<UnloadQuota>,
	answers: impl IntoIterator<Item = Result<UnloadQuota, ReadFailed>>,
) -> UnloadQuotaTracker {
	let tracker = UnloadQuotaTracker::new(ScriptedQuotaSource::new(answers));
	if let Some(quota) = quota {
		tracker.record_build(quota, &[]);
	}
	tracker
}

/// An [`UnloadQuotaSource`] that gives the scripted answers in their order, and notes
/// the period of each read.
pub struct ScriptedQuotaSource {
	answers: Mutex<VecDeque<Result<UnloadQuota, ReadFailed>>>,
	reads: Mutex<Vec<u32>>,
}

impl ScriptedQuotaSource {
	/// A source with these answers. It panics at a read after the last one.
	pub fn new(answers: impl IntoIterator<Item = Result<UnloadQuota, ReadFailed>>) -> Arc<Self> {
		let answers = Mutex::new(answers.into_iter().collect());
		Arc::new(Self { answers, reads: Mutex::default() })
	}

	/// The periods that were read, in order.
	pub fn reads(&self) -> Vec<u32> {
		self.reads.lock().expect("no reader panics").clone()
	}
}

#[async_trait::async_trait]
impl UnloadQuotaSource for ScriptedQuotaSource {
	async fn read_quota(
		&self,
		period: u32,
		_: Option<HashAndNumber>,
	) -> Result<UnloadQuota, ReadFailed> {
		self.reads.lock().expect("no reader panics").push(period);
		tokio::task::yield_now().await;
		let mut answers = self.answers.lock().expect("no reader panics");
		answers.pop_front().expect("no read more than scripted")
	}
}

/// The committed state of `db`.
pub fn view(db: &Db) -> Snapshot {
	block_on(db.read(snapshot)).expect("the store is readable")
}

/// The assets of a transaction that only consumes `input`.
pub fn spend(input: Asset) -> RecordAssets {
	RecordAssets { inputs: vec![input], ..RecordAssets::default() }
}

/// The assets of a transaction that only creates `output`.
pub fn mint(output: Asset) -> RecordAssets {
	RecordAssets { outputs: vec![output], ..RecordAssets::default() }
}

/// Allocates a coin in the main purse, and stores `read` of it as made at `now`.
pub fn hold_coin(db: &Db, exponent: u8, read: CoinRead, now: u64) -> Asset {
	let coin = allocate_asset(db, AssetKind::Coin, exponent);
	observe_coin(db, coin, read, now);
	coin
}

/// Allocates an entry in the main purse, and stores `read` of it as made at `now`.
pub fn hold_entry(db: &Db, exponent: u8, read: EntryRead, now: u64) -> Asset {
	let entry = allocate_asset(db, AssetKind::Entry, exponent);
	observe_entry(db, entry, read, now);
	entry
}

/// Allocates one asset in the main purse.
pub fn allocate_asset(db: &Db, kind: AssetKind, exponent: u8) -> Asset {
	let exponent = Exponent::new(exponent).expect("the exponent is legal");
	block_on(db.write(move |tx| allocate(tx, PurseId::MAIN, kind, &[Some(exponent)])))
		.expect("the store is writable")[0]
}

/// Stores `read` of `coin` as made at `now`.
pub fn observe_coin(db: &Db, coin: Asset, read: CoinRead, now: u64) {
	store_reads(db, HashMap::from([(coin, Ok(read))]), HashMap::new(), now);
}

/// Notes that the read of `coin` failed at `now`.
pub fn observe_failed_coin_read(db: &Db, coin: Asset, now: u64) {
	store_reads(db, HashMap::from([(coin, Err(ReadFailed))]), HashMap::new(), now);
}

/// Stores `read` of `entry` as made at `now`.
pub fn observe_entry(db: &Db, entry: Asset, read: EntryRead, now: u64) {
	store_reads(db, HashMap::new(), HashMap::from([(entry, Ok(read))]), now);
}

/// Stores the reads as made at `now` at the best block 1, while the genesis block is
/// finalized.
fn store_reads(
	db: &Db,
	coins: HashMap<Asset, Result<CoinRead, ReadFailed>>,
	entries: HashMap<Asset, Result<EntryRead, ReadFailed>>,
	now: u64,
) {
	let at = HashAndNumber { number: 1, hash: H256::repeat_byte(1) };
	let reads = BlockReads { at, finalized: 0, run: stack_run(), coins, entries };
	block_on(db.write(move |tx| record_observations(tx, &reads, now, 255)))
		.expect("the store is writable");
}

/// A coin of `exponent` as the chain shows it.
pub fn present_coin(exponent: u8, age: u32, locked_until: Option<u64>) -> CoinRead {
	let exponent = Exponent::new(exponent).expect("the exponent is legal");
	CoinRead::Present(CoinOnChain { exponent, age, locked_until })
}

/// An entry in `ring`, whose root includes its key.
pub fn entry_in_ring(ring: u32) -> EntryOnChain {
	EntryOnChain {
		ring,
		revision: 1,
		page: 0,
		position: 0,
		members: 10,
		included: 10,
		closed: false,
		expires_at: None,
		locked_until: None,
		unloaded: None,
	}
}
