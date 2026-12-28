//! Registering an installation on the live Paseo Next Asset Hub. Ignored by
//! default; run with
//! `cargo test -p truapi --all-features --lib registrar::tests::live -- --ignored --nocapture`.
//!
//! The whole registration needs a person in a People ring, whose PGAS pays for
//! it: `TRUAPI_LIVE_PERSON_MNEMONIC` names one, and that test skips without it.
//! Each run spends one of the person's PGAS slots for the day.

use core::time::Duration;
use std::collections::HashSet;

use subxt::utils::H256;
use trinity_stack::Descriptor;

use super::*;
use crate::{
	chain::{
		ChainHeads, EvmContractCaller, ExtrinsicService, FixedExtensionVersions,
		bundled_paseo_next_v2, live_chains, tokio_spawner,
	},
	chain_runtime::{ChainAccess, ChainRuntime},
	durable::{DurableRegistry, live_engine},
	host_internal::extrinsic::Sr25519Signer,
	host_logic::{dotns_gateway::account_to_h160, root_entropy::RootEntropy},
	installation_registry::{
		ContractRegistryCallBuilder, DataStoreKeys, RegisteredInstallations, RegistryDomainDeps,
		with_installation_registry,
	},
	nft::ASSET_HUB_PIPELINE,
	pgas_claims::{LivePerson, with_pgas_claims},
	runtime::{
		AuthorityError,
		statement_allowance::{fetch_metadata, rpc::RpcClient},
	},
	store::open_temporary_core_db,
	time::RealTimer,
};

/// A fresh data store account, whose records are the bare installation ids.
struct FreshAccount(schnorrkel::Keypair);

impl FreshAccount {
	fn generate() -> Arc<Self> {
		let seed = schnorrkel::MiniSecretKey::from_bytes(&rand::random::<[u8; 32]>()).unwrap();
		Arc::new(Self(seed.expand_to_keypair(schnorrkel::ExpansionMode::Ed25519)))
	}
}

impl DataStoreKeys for FreshAccount {
	fn data_store_owner(&self) -> Result<[u8; 20], AuthorityError> {
		Ok(account_to_h160(&self.0.public.to_bytes()))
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
		Ok(Sr25519Signer::from_keypair(&self.0))
	}
}

fn contract(stack: &Descriptor) -> [u8; 20] {
	stack
		.contract_address("accountDataStore")
		.expect("the stack names the contract")
}

/// The call builder of the core on the live `asset_hub`, for the account of `keys`.
fn live_call_builder(
	asset_hub: &ChainAccess,
	keys: &Arc<FreshAccount>,
) -> ContractRegistryCallBuilder {
	let runtime = asset_hub.runtime.clone();
	let versions = FixedExtensionVersions::one_chain(asset_hub.genesis, ASSET_HUB_PIPELINE);
	let extrinsics = ExtrinsicService::over_chain(runtime.clone(), Arc::new(versions));
	let caller = EvmContractCaller::new(runtime, extrinsics, asset_hub.genesis);
	let keys: Arc<dyn DataStoreKeys> = keys.clone();
	ContractRegistryCallBuilder {
		caller,
		asset_hub: asset_hub.clone(),
		keys: Arc::downgrade(&keys),
	}
}

fn live_asset_hub(stack: &Descriptor) -> ChainAccess {
	let asset_hub = stack.chain("AssetHub").expect("the stack has an Asset Hub");
	let runtime: ChainRuntime = live_chains([asset_hub]);
	ChainAccess::new(runtime, H256(asset_hub.genesis()))
}

/// The core claims PGAS for an account that cannot pay. It must read that from a
/// fresh account, and from the error that the simulation of a poor one gives.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the live Paseo Next Asset Hub"]
async fn a_fresh_account_cannot_pay_for_its_registration() {
	let stack = bundled_paseo_next_v2();
	let (asset_hub, keys) = (live_asset_hub(&stack), FreshAccount::generate());
	let call_builder = live_call_builder(&asset_hub, &keys);

	let funds = call_builder.read_funds(contract(&stack), ID).await.unwrap();
	let refused = call_builder.build_write(contract(&stack), ID).await.unwrap_err();

	assert!(!funds.covers_write);
	let connection = asset_hub.legacy_connection().await.unwrap();
	let metadata = fetch_metadata(&RpcClient::new(connection.raw_rpc_client)).await.unwrap();
	let [pallet, error] = metadata.error_indices("Revive", "StorageDepositNotEnoughFunds").unwrap();
	let module_error = hex::encode([3, pallet, error, 0, 0, 0]);
	assert!(refused.to_string().contains(&module_error), "{refused:?}");
}

/// A new wallet whose PGAS `person` claims, and what its registrar runs on.
struct NewWallet {
	id: InstallationId,
	db: Db,
	deps: RegistrationDeps,
	registered: Arc<RegisteredInstallations>,
	/// The keys, which the call builder and the reader only borrow.
	_keys: Arc<dyn DataStoreKeys>,
}

fn new_wallet(stack: &Descriptor, person: &Arc<LivePerson>, db: Db) -> NewWallet {
	let (id, contract) = (InstallationId(rand::random()), contract(stack));
	let asset_hub = ChainAccess::new(person.chain.clone(), person.genesis);
	let account = FreshAccount::generate();
	let call_builder: Arc<dyn RegistryCallBuilder> =
		Arc::new(live_call_builder(&asset_hub, &account));
	let keys: Arc<dyn DataStoreKeys> = account;
	let registered = RegisteredInstallations::new(asset_hub, contract, Arc::downgrade(&keys));
	let (registered, host) = (Arc::new(registered), Arc::new(TestInstallation::active(id)));
	let claims = with_pgas_claims(DurableRegistry::new(), person.genesis, person.clone());
	let domain = RegistryDomainDeps {
		db: db.clone(),
		genesis: person.genesis,
		call_builder: call_builder.clone(),
		registered: registered.clone(),
		host: host.clone(),
	};
	let served = with_installation_registry(claims, domain);
	let engine = live_engine(&person.chain, db.clone(), served);
	let deps = RegistrationDeps {
		contract,
		claims: PgasClaims::new(engine.clone()),
		engine,
		call_builder,
		host,
		session_state: signed_in_session(),
		timer: Arc::new(RealTimer),
		spawner: tokio_spawner(),
	};
	NewWallet { id, db, deps, registered, _keys: keys }
}

/// The whole registration of a new wallet: a claim of PGAS into its account, the
/// write that waits for it, and the contract's list.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the live Paseo Next chains and a person's mnemonic"]
async fn a_new_installation_is_registered_in_the_live_contract() {
	let Ok(mnemonic) = std::env::var("TRUAPI_LIVE_PERSON_MNEMONIC") else {
		eprintln!("skipped: TRUAPI_LIVE_PERSON_MNEMONIC is not set");
		return;
	};
	let entropy = RootEntropy::new(bip39::Mnemonic::parse(mnemonic.trim()).unwrap().to_entropy());
	let stack = bundled_paseo_next_v2();
	let person = Arc::new(LivePerson::connect(&stack, entropy).await);
	let (_dir, db) = open_temporary_core_db();
	let NewWallet { id, db, deps, registered, _keys } = new_wallet(&stack, &person, db);

	let registrar = InstallationIdRegistrar::start(db, id, Some(deps), 0).await.unwrap();
	let is_registered = |state: &RegistrationState| *state == RegistrationState::Registered;
	let mut states = registrar
		.observe_registration()
		.filter(|state| future::ready(is_registered(state)));
	let settled = tokio::time::timeout(Duration::from_mins(5), states.next()).await;

	assert_eq!(settled.expect("registered in time"), Some(RegistrationState::Registered));
	let finalized = person.chain.finalized_block(person.genesis).await.unwrap();
	let listed = registered.read_installations(finalized.hash).await.unwrap();
	assert_eq!(listed, HashSet::from([id]));
}
