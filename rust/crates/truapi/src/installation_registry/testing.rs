//! Fixtures shared by the tests of the registry writes and of the registrar: a call
//! builder whose funds a test sets, an engine that serves the writes and their
//! claims, and a node that runs the contract.

use std::{collections::HashSet, sync::Arc};

use alloy_primitives::Bytes;
use alloy_sol_types::SolCall;
use futures::executor::block_on;
use parity_scale_codec::Encode;
use parking_lot::Mutex;
use serde_json::{Value, json};
use subxt::{
	Metadata,
	utils::{AccountId32, H256},
};

use super::{
	DataStoreKeys, RegisteredInstallations, RegistryCallBuilder, RegistryDomainDeps, RegistryWrite,
	call_builder::PayerFunds, getCoinageInstallationsCall, with_installation_registry,
};
use crate::{
	Spawner,
	chain::{
		ContractResult, ExecReturnValue, MortalExtrinsic, Node, RawDispatchError, StorageDeposit,
		Weight,
	},
	chain_runtime::{ChainAccess, ChainRuntime},
	durable::{DurableRegistry, DurableTxEngine, DurableTxId, engine_on, extrinsic},
	host_internal::extrinsic::Sr25519Signer,
	installation::{InstallationId, InstallationProvider},
	pgas_claims::{FakeClaimBuilder, transient, with_pgas_claims},
	runtime::AuthorityError,
	store::Db,
	test_support::ScriptedProvider,
};

/// The contract that the tests register in.
pub const CONTRACT: [u8; 20] = [0x58; 20];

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

/// What a [`FakeRegistryCallBuilder`] says about the balance of the payer.
#[derive(Clone, Copy)]
pub enum Funds {
	/// It covers a write.
	Enough,
	/// It does not cover a write.
	TooLittle,
	/// It cannot be read, for example without a connection.
	Unreadable,
}

/// A builder whose payer has the funds a test sets, and whose every build
/// succeeds.
pub struct FakeRegistryCallBuilder {
	funds: Mutex<Funds>,
	/// The block that the funds are read at.
	block: Mutex<u64>,
	/// The write of each question about funds and of each build, in order.
	asked_writes: Mutex<Vec<RegistryWrite>>,
}

/// The block that a [`FakeRegistryCallBuilder`] reads the funds at until a test moves it.
const FIRST_BLOCK: u64 = 10;

impl FakeRegistryCallBuilder {
	/// A builder whose payer has `funds`.
	pub fn with_funds(funds: Funds) -> Arc<Self> {
		Arc::new(Self {
			funds: Mutex::new(funds),
			block: Mutex::new(FIRST_BLOCK),
			asked_writes: Mutex::default(),
		})
	}

	/// The write of each question about funds and of each build so far, in order.
	pub fn asked_writes(&self) -> Vec<RegistryWrite> {
		self.asked_writes.lock().clone()
	}

	/// Changes the funds of the payer.
	pub fn set_funds(&self, funds: Funds) {
		*self.funds.lock() = funds;
	}

	/// Changes the block that the funds are read at.
	pub fn set_block(&self, block: u64) {
		*self.block.lock() = block;
	}
}

#[async_trait::async_trait]
impl RegistryCallBuilder for FakeRegistryCallBuilder {
	fn payer(&self) -> anyhow::Result<AccountId32> {
		Ok(PAYER)
	}

	async fn read_funds(
		&self,
		contract: [u8; 20],
		installation: InstallationId,
	) -> anyhow::Result<PayerFunds> {
		self.asked_writes.lock().push(RegistryWrite { installation, contract });
		let covers_write = match *self.funds.lock() {
			Funds::Enough => true,
			Funds::TooLittle => false,
			Funds::Unreadable => anyhow::bail!("no connection"),
		};
		Ok(PayerFunds { covers_write, block: *self.block.lock() })
	}

	async fn build_write(
		&self,
		contract: [u8; 20],
		installation: InstallationId,
	) -> anyhow::Result<MortalExtrinsic> {
		self.asked_writes.lock().push(RegistryWrite { installation, contract });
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
	let deps = RegistryDomainDeps { db: db.clone(), genesis, call_builder, registered, host };
	engine_on(db, with_installation_registry(registry, deps))
}

/// One stored try of a write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredWrite {
	/// Its transaction.
	pub id: DurableTxId,
	/// The PGAS claim that it waits for.
	pub claim: Option<DurableTxId>,
}

/// Every stored try of `write`, in the order they were stored.
pub fn stored_writes(db: &Db, write: RegistryWrite) -> Vec<StoredWrite> {
	let query = r#"
		SELECT durable_tx.id, durable_tx_dependency.depends_on
		FROM durable_tx
		LEFT JOIN durable_tx_dependency ON durable_tx_dependency.tx_id = durable_tx.id
		WHERE durable_tx.group_id = :group
		ORDER BY durable_tx.id
	"#;
	let group = write.group();
	let read = db.read(move |conn| {
		let mut statement = conn.prepare(query)?;
		let rows = statement.query_map(&[(":group", group.as_str())], |row| {
			let claim: Option<i64> = row.get(1)?;
			Ok(StoredWrite { id: DurableTxId(row.get(0)?), claim: claim.map(DurableTxId) })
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
	let listed = listed.to_vec();
	registered_installations_by_block(move |_| listed.clone())
}

/// The same, when [`CONTRACT`] lists `listed_at(hash)` at the block with `hash`.
pub fn registered_installations_by_block(
	listed_at: impl Fn(H256) -> Vec<InstallationId> + Send + Sync + 'static,
) -> (Arc<dyn DataStoreKeys>, RegisteredInstallations) {
	let asset_hub = scripted_asset_hub(move |method, params| {
		if method != "state_call" || params[0] != "ReviveApi_call" {
			return None;
		}
		let at: H256 = serde_json::from_value(params[2].clone()).expect("a read names its block");
		let records: Vec<Bytes> = listed_at(at).iter().map(|id| id.0.to_vec().into()).collect();
		let list = getCoinageInstallationsCall::abi_encode_returns(&records);
		Some(simulation_output(Ok(ExecReturnValue { flags: 0, data: list })))
	});
	let keys: Arc<dyn DataStoreKeys> = Arc::new(PlainRecords);
	let registered = RegisteredInstallations::new(asset_hub, CONTRACT, Arc::downgrade(&keys));
	(keys, registered)
}

/// The deposit that a simulated call charges at most.
pub const DEPOSIT: u128 = 600;

/// The output of `ReviveApi_call` for a call that ends in `result`.
pub fn simulation_output(result: Result<ExecReturnValue, RawDispatchError>) -> Vec<u8> {
	ContractResult {
		_weight_consumed: Weight { ref_time: 10, proof_size: 20 },
		weight_required: Weight { ref_time: 300, proof_size: 400 },
		storage_deposit: StorageDeposit::Charge(DEPOSIT),
		max_storage_deposit: StorageDeposit::Charge(DEPOSIT),
		_gas_consumed: 70,
		result,
	}
	.encode()
}

const ASSET_HUB_METADATA: &[u8] =
	include_bytes!("../../tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale");

/// The metadata that [`scripted_asset_hub`] serves.
pub fn asset_hub_metadata() -> Metadata {
	Metadata::decode_from(ASSET_HUB_METADATA).expect("the metadata fixture decodes")
}

/// The best block of [`scripted_asset_hub`].
pub const BEST_BLOCK: u64 = 6;

/// An Asset Hub that answers a request with the bytes `answer` gives for its
/// method and parameters, and as a node without any state when it gives none.
pub fn scripted_asset_hub(
	answer: impl Fn(&str, &Value) -> Option<Vec<u8>> + Send + Sync + 'static,
) -> ChainAccess {
	let mut node = Node::new(4, BEST_BLOCK);
	node.metadata = ASSET_HUB_METADATA;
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
