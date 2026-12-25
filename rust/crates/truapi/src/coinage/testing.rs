//! Fixtures shared by the coinage layer's tests.

mod plugin_doubles;

pub use plugin_doubles::{
	BEST_HASH, ENTROPY, FINALIZED_HASH, FakeChain, FixedSeed, LonePerson, NoPerson,
};

use std::{collections::HashMap, sync::Arc};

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
		self, AssetKind, BlockReads, BlockRef, CoinOnChain, CoinRead, EntryOnChain, EntryRead,
		ReadOutcome, Subject, UnloadAllowance, allocate, initialize_on_first_start,
		record_observations, snapshot,
	},
	operation::OpKey,
	params::{InstanceRecord, validate},
	registration::{Admission, RecordAssets, RegisterError, coinage_domain, register},
};
use crate::{
	durable::{
		DeferredDurableTx, DeferredSubmission, DurableRegistry, DurableRequest, DurableTxEngine,
		DurableTxEntry, DurableTxId, PolicyError, PolicyParams, Preparation, RegistrationError,
		SubmissionPolicy, Unobservable, VerdictFailureKind, WaitCondition,
	},
	installation::{InstallationId, load_or_create_installation},
	installation_registry::{
		store_write,
		testing::{FakeRegistryWriter, Funds, registry_engine, registry_write, stored_writes},
	},
	nft::TestInstallation,
	platform::StackRun,
	runtime::personhood::PersonhoodCollection,
	store::{Db, DbError, open_memory_core_db},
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

/// The installation that [`started_store`] allocates under.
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

/// A store that names [`INSTALLATION`] and on which the layer has started with
/// `policy`, at time 0.
pub fn started_store(policy: PrivacyPolicy) -> Db {
	let db = open_memory_core_db();
	let started = db.write(move |tx| {
		load_or_create_installation(tx, INSTALLATION, 0)?;
		initialize_on_first_start(tx, &policy, None, 0)
	});
	block_on(started)
		.expect("the store is writable")
		.expect("there is no backup to decode");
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

/// Registers one record per entry of `records` under `operation`, writing C1's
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
			.expect("the rows are readable")
	}));
	match registered {
		Ok((ids, ())) => Ok(ids),
		Err(RegistrationError::Hook(error)) => Err(error),
		Err(other) => panic!("the registration did not run: {other}"),
	}
}

/// The time tests classify at, in Unix seconds.
pub const NOW: u64 = 1_000_000;

/// A store the layer has started on, and helpers to hold assets in it.
pub struct TestWallet {
	/// The store.
	pub db: Db,
}

impl TestWallet {
	/// A wallet with the given policy, whose chain allows 20 free unload
	/// tokens a period.
	pub fn new(policy: PrivacyPolicy) -> Self {
		let db = started_store(policy);
		block_on(db.write(|tx| observe_allowance(tx, 20))).expect("the allowance is stored");
		Self { db }
	}

	/// Records that [`INSTALLATION`] is registered for good in the contract that
	/// `installation_registry::testing` names.
	pub fn register_installation(&self) {
		let host = Arc::new(TestInstallation::active(INSTALLATION));
		let writer = FakeRegistryWriter::with_funds(Funds::Unreadable);
		let engine = registry_engine(self.db.clone(), writer, host);
		let write = registry_write(INSTALLATION);
		block_on(store_write(&engine, write, None)).expect("the write is stored once");
		set_status(&self.db, stored_writes(&self.db, write)[0].0, "FINALIZED_SUCCESS", None);
	}

	/// An asset allocated in `purse`, observed as `read` a little before
	/// [`NOW`].
	pub fn hold(&self, purse: PurseId, kind: AssetKind, exponent: u8, read: ReadOutcome) -> Asset {
		let outputs = [Exponent::new(exponent).expect("a legal exponent")];
		let asset = block_on(self.db.write(move |tx| allocate(tx, purse, kind, &outputs)))
			.expect("allocated")[0];
		let reads = reads_at_block_one(vec![(Subject::Asset(asset), read)]);
		block_on(self.db.write(move |tx| record_observations(tx, &reads, NOW - 100, 255)))
			.expect("observed");
		asset
	}

	/// A spendable coin of the main purse.
	pub fn coin(&self, exponent: u8) -> Asset {
		self.hold(PurseId::MAIN, AssetKind::Coin, exponent, coin_read(exponent))
	}

	/// A spendable entry of the main purse, in `ring`.
	pub fn entry(&self, exponent: u8, ring: u32) -> Asset {
		self.hold(PurseId::MAIN, AssetKind::Entry, exponent, entry_read(ring))
	}

	/// The store as committed now.
	pub fn view(&self) -> Snapshot {
		block_on(self.db.read(snapshot)).expect("a snapshot")
	}
}

/// A young, unlocked coin as F1 reads it.
pub fn coin_read(exponent: u8) -> ReadOutcome {
	let exponent = Exponent::new(exponent).expect("a legal exponent");
	ReadOutcome::Coin(CoinRead::Present(CoinOnChain { exponent, age: 0, locked_until: None }))
}

/// An entry whose key the root of `ring` includes, as F1 reads it.
pub fn entry_read(ring: u32) -> ReadOutcome {
	ReadOutcome::Entry(EntryRead::Included(entry_in_ring(ring)))
}

/// Writes the durability layer's status of `record`; a success is recorded
/// at block 1.
pub fn set_status(
	db: &Db,
	record: DurableTxId,
	status: &'static str,
	failure: Option<&'static str>,
) {
	let success = status.ends_with("SUCCESS");
	block_on(db.write(move |tx| {
		tx.execute(
			"UPDATE durable_tx SET status = ?1, failure_kind = ?2, success_number = ?3, success_hash = ?4,
			 tx_hash = ?5 WHERE id = ?6",
			rusqlite::params![
				status,
				failure,
				success.then_some(1),
				success.then_some([1u8; 32].to_vec()),
				[record.0 as u8; 32].to_vec(),
				record.0,
			],
		)?;
		Ok(())
	}))
	.expect("the status is written");
}

/// Stores `tokens` as the free unload tokens of one period, read at block 1,
/// as the wallet of a member of People holds it once its chain was observed.
pub fn observe_allowance(tx: &rusqlite::Transaction<'_>, tokens: u32) -> Result<(), DbError> {
	let allowance = UnloadAllowance { collection: PersonhoodCollection::People, tokens };
	let read = (Subject::UnloadAllowance, ReadOutcome::UnloadAllowance(allowance));
	ledger::record_observations(tx, &reads_at_block_one(vec![read]), 0, 255)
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

/// `reads` as made at the best block 1 while the genesis block is finalized.
pub fn reads_at_block_one(reads: Vec<(Subject, ReadOutcome)>) -> BlockReads {
	let at = BlockRef { number: 1, hash: [1; 32] };
	BlockReads { at, finalized: 0, run: stack_run(), reads }
}
