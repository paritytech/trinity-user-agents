//! Fixtures shared by the tests of the registry writes and of the registrar: a call
//! builder without a chain, an engine that serves the writes and their claims, and a node
//! that runs the contract.

use core::sync::atomic::{AtomicBool, Ordering};
use std::{collections::HashSet, sync::Arc};

use alloy_primitives::Bytes;
use alloy_sol_types::SolCall;
use futures::executor::block_on;
use parity_scale_codec::Encode;
use parking_lot::Mutex;
use serde_json::{Value, json};
use sp_crypto_hashing::twox_128;
use subxt::{
	Metadata,
	utils::{AccountId32, H256},
};

use super::{
	DataStoreKeys, RegisteredInstallations, RegistryCallBuilder, RegistryDomainDeps, RegistryWrite,
	getCoinageInstallationsCall, store_write, with_installation_registry,
};
use crate::{
	Spawner,
	chain::{ContractResult, ExecReturnValue, MortalExtrinsic, Node, StorageDeposit, Weight},
	chain_runtime::{ChainAccess, ChainRuntime},
	durable::{DurableRegistry, DurableTxEngine, DurableTxId, engine_on, extrinsic},
	host_internal::extrinsic::Sr25519Signer,
	installation::{InstallationId, InstallationProvider},
	pgas_claims::{FakeClaimBuilder, PgasClaimRetryLimit, PgasClaims, transient, with_pgas_claims},
	runtime::AuthorityError,
	store::Db,
	test_support::ScriptedProvider,
};

/// The contract that the tests register in.
pub const CONTRACT: [u8; 20] = [0x58; 20];

/// The time of the blocks of a node, unless a test names another one, in Unix seconds.
const BLOCK_TIME: u64 = 1_000_000;

/// The account that owns the list and pays for the writes.
pub const PAYER: AccountId32 = AccountId32([0x77; 32]);

/// The write of `installation` into [`CONTRACT`].
pub fn registry_write(installation: InstallationId) -> RegistryWrite {
	RegistryWrite { installation, contract: CONTRACT }
}

/// Keys whose records are the 32 installation id bytes themselves.
pub struct PlainRecords;

impl DataStoreKeys for PlainRecords {
	fn data_store_owner(&self) -> Result<[u8; 20], AuthorityError> {
		Ok([0x11; 20])
	}

	fn decrypt_installation_records(
		&self,
		records: &[Vec<u8>],
	) -> Result<HashSet<InstallationId>, AuthorityError> {
		Ok(records.iter().filter_map(|record| record.clone().try_into().ok()).collect())
	}

	fn encrypt_installation_record(
		&self,
		installation: InstallationId,
	) -> Result<Vec<u8>, AuthorityError> {
		Ok(installation.0.to_vec())
	}

	fn data_store_signer(&self) -> Result<Sr25519Signer, AuthorityError> {
		let seed = schnorrkel::MiniSecretKey::from_bytes(&[3; 32]).expect("32 bytes are a seed");
		let keypair = seed.expand_to_keypair(schnorrkel::ExpansionMode::Ed25519);
		Ok(Sr25519Signer::from_keypair(&keypair))
	}
}

/// A builder whose every build succeeds, unless a test lets them fail.
#[derive(Default)]
pub struct FakeRegistryCallBuilder {
	/// Whether no write can be built, for example because the payer holds no PGAS.
	pub failing: AtomicBool,
	/// The write of each build, in order.
	asked_writes: Mutex<Vec<RegistryWrite>>,
}

impl FakeRegistryCallBuilder {
	/// The write of each build so far, in order.
	pub fn asked_writes(&self) -> Vec<RegistryWrite> {
		self.asked_writes.lock().clone()
	}
}

#[async_trait::async_trait]
impl RegistryCallBuilder for FakeRegistryCallBuilder {
	fn payer(&self) -> anyhow::Result<AccountId32> {
		Ok(PAYER)
	}

	async fn build_write(
		&self,
		contract: [u8; 20],
		installation: InstallationId,
	) -> anyhow::Result<MortalExtrinsic> {
		self.asked_writes.lock().push(RegistryWrite { installation, contract });
		anyhow::ensure!(!self.failing.load(Ordering::SeqCst), "the test fails this build");
		Ok(extrinsic(1, 130, 64))
	}
}

/// An engine over `db` that serves the writes, built by `call_builder` while `host`
/// is active, and PGAS claims that are never built. Its chain stands still.
pub fn registry_engine(
	db: Db,
	call_builder: Arc<dyn RegistryCallBuilder>,
	host: Arc<dyn InstallationProvider>,
) -> Arc<DurableTxEngine> {
	let genesis = H256::zero();
	let claims = FakeClaimBuilder::failing_with(transient);
	let registry = with_pgas_claims(DurableRegistry::new(), genesis, claims);
	let registered = Arc::new(registered_installations(&[]).1);
	let deps = RegistryDomainDeps { genesis, call_builder, registered, host };
	engine_on(db, with_installation_registry(registry, deps))
}

/// Stores `write` and the claim that pays for it, as the registrar does.
pub fn store_write_with_claim(engine: &Arc<DurableTxEngine>, write: RegistryWrite) {
	let claims = PgasClaims::new(engine.clone());
	let claim = block_on(claims.claim_or_find_active(PAYER, PgasClaimRetryLimit::Indefinite))
		.expect("the claim is stored");
	block_on(store_write(engine, write, claim)).expect("the write is stored once");
}

/// One stored try of a write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredWrite {
	/// Its transaction.
	pub id: DurableTxId,
	/// The PGAS claim that it waits for.
	pub claim: DurableTxId,
}

/// Every stored try of `write`, in the order they were stored.
pub fn stored_writes(db: &Db, write: RegistryWrite) -> Vec<StoredWrite> {
	let query = r#"
		SELECT durable_tx.id, durable_tx_dependency.depends_on
		FROM durable_tx
		JOIN durable_tx_dependency ON durable_tx_dependency.tx_id = durable_tx.id
		WHERE durable_tx.group_id = :group
		ORDER BY durable_tx.id
	"#;
	let group = write.group();
	let read = db.read(move |conn| {
		let mut statement = conn.prepare(query)?;
		let rows = statement.query_map(&[(":group", group.as_str())], |row| {
			Ok(StoredWrite { id: DurableTxId(row.get(0)?), claim: DurableTxId(row.get(1)?) })
		})?;
		Ok(rows.collect::<Result<_, _>>()?)
	});
	block_on(read).expect("the ledger is readable")
}

/// The installations that [`CONTRACT`] lists at every block, read with
/// [`PlainRecords`]. The keys have to live as long as the reader.
pub fn registered_installations(
	listed: &[InstallationId],
) -> (Arc<dyn DataStoreKeys>, RegisteredInstallations) {
	registered_installations_at(BLOCK_TIME, listed)
}

/// The same, on a node whose blocks have the time `block_time`, in Unix seconds.
pub fn registered_installations_at(
	block_time: u64,
	listed: &[InstallationId],
) -> (Arc<dyn DataStoreKeys>, RegisteredInstallations) {
	let listed = listed.to_vec();
	read_installations_through(block_time, move |_| listed.clone())
}

/// The same, when [`CONTRACT`] lists `listed_at(hash)` at the block with `hash`.
pub fn registered_installations_by_block(
	listed_at: impl Fn(H256) -> Vec<InstallationId> + Send + Sync + 'static,
) -> (Arc<dyn DataStoreKeys>, RegisteredInstallations) {
	read_installations_through(BLOCK_TIME, listed_at)
}

fn read_installations_through(
	block_time: u64,
	listed_at: impl Fn(H256) -> Vec<InstallationId> + Send + Sync + 'static,
) -> (Arc<dyn DataStoreKeys>, RegisteredInstallations) {
	let asset_hub = asset_hub_with_block_time(block_time, move |method, params| {
		if method != "state_call" || params[0] != "ReviveApi_call" {
			return None;
		}
		let at: H256 = serde_json::from_value(params[2].clone()).expect("a read names its block");
		let records: Vec<Bytes> = listed_at(at).iter().map(|id| id.0.to_vec().into()).collect();
		let list = getCoinageInstallationsCall::abi_encode_returns(&records);
		Some(simulation_output(list))
	});
	let keys: Arc<dyn DataStoreKeys> = Arc::new(PlainRecords);
	let registered = RegisteredInstallations::new(asset_hub, CONTRACT, Arc::downgrade(&keys));
	(keys, registered)
}

/// The output of `ReviveApi_call` for a call that succeeds and returns `data`.
pub fn simulation_output(data: Vec<u8>) -> Vec<u8> {
	ContractResult {
		_weight_consumed: Weight { ref_time: 10, proof_size: 20 },
		weight_required: Weight { ref_time: 300, proof_size: 400 },
		storage_deposit: StorageDeposit::Charge(600),
		max_storage_deposit: StorageDeposit::Charge(600),
		_gas_consumed: 70,
		result: Ok(ExecReturnValue { flags: 0, data }),
	}
	.encode()
}

const ASSET_HUB_METADATA: &[u8] =
	include_bytes!("../../tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale");

/// The metadata that [`scripted_asset_hub`] serves.
pub fn asset_hub_metadata() -> Metadata {
	Metadata::decode_from(ASSET_HUB_METADATA).expect("the metadata fixture decodes")
}

/// An Asset Hub that answers a request with the bytes `answer` gives for its
/// method and parameters, and as a node without any state when it gives none.
pub fn scripted_asset_hub(
	answer: impl Fn(&str, &Value) -> Option<Vec<u8>> + Send + Sync + 'static,
) -> ChainAccess {
	asset_hub_with_block_time(BLOCK_TIME, answer)
}

/// The same, on a node whose finalized block has the time `block_time`, in Unix seconds.
fn asset_hub_with_block_time(
	block_time: u64,
	answer: impl Fn(&str, &Value) -> Option<Vec<u8>> + Send + Sync + 'static,
) -> ChainAccess {
	let finalized = 4;
	let mut node = Node::new(finalized, 6);
	node.metadata = ASSET_HUB_METADATA;
	let timestamp_key = [twox_128(b"Timestamp"), twox_128(b"Now")].concat();
	node.store_at_block(finalized, vec![(timestamp_key, (block_time * 1000).encode())]);
	let node = Mutex::new(node);
	let provider = ScriptedProvider::with_frames(move |request| {
		let parsed: Value = serde_json::from_str(request).expect("a request is JSON");
		let method = parsed["method"].as_str().expect("a request names its method");
		let Some(bytes) = answer(method, &parsed["params"]) else {
			return node.lock().respond(request);
		};
		let result = format!("0x{}", hex::encode(bytes));
		vec![json!({"jsonrpc": "2.0", "id": parsed["id"], "result": result}).to_string()]
	});
	let runtime = ChainRuntime::new(Arc::new(provider), Spawner::for_test());
	ChainAccess::new(runtime, H256([0xab; 32]))
}
