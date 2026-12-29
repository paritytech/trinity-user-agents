//! Reads and writes the installations a seed registered in the
//! `AccountDataStore` contract on Asset Hub.
//!
//! The apps register each installation, encrypted under a key only the seed
//! can derive, before handing it out. [`RegisteredInstallations`] reads the
//! seed's encrypted records and decrypts them through [`DataStoreKeys`],
//! which keeps the seed in the signing host.
//!
//! The core writes a record through the durable engine. [`store_write`] stores the
//! write of one installation, [`ContractRegistryCallBuilder`] builds its contract call,
//! and [`is_registered`] and [`observe_registered`] tell whether it succeeded. The engine
//! serves these writes once [`with_installation_registry`] added their domain.

mod call_builder;
mod durable_writes;

pub use call_builder::{ContractRegistryCallBuilder, RegistryCallBuilder};
pub use durable_writes::{
	RegistryDomainDeps, RegistryWrite, StoreWriteError, has_open_or_successful_write,
	is_registered, observe_registered, store_write, with_installation_registry,
};

use std::{
	collections::HashSet,
	sync::{Arc, Weak},
};

use alloy_sol_types::SolCall;
use subxt::utils::H256;

use crate::{
	chain::{
		ChainHeads, EvmContractCaller, EvmContractError, RpcClientAtBlock, RuntimeApiCaller,
		StorageWatchError, TimedBlock, read_block_time,
	},
	chain_runtime::{ChainAccess, RuntimeFailure},
	host_internal::extrinsic::Sr25519Signer,
	installation::InstallationId,
	runtime::AuthorityError,
};

alloy_sol_types::sol! {
	function getCoinageInstallations(address owner) external view returns (bytes[] memory);
}

/// Reads the seed's installation records with keys derived from its
/// `//datastore` account, without handing out the seed.
pub trait DataStoreKeys: Send + Sync {
	/// The H160 the contract keeps the records under. Fails without a
	/// session.
	fn data_store_owner(&self) -> Result<[u8; 20], AuthorityError>;

	/// The distinct installations in `records` that were encrypted under this
	/// seed, skipping every other record. Fails without a session.
	fn decrypt_installation_records(
		&self,
		records: &[Vec<u8>],
	) -> Result<HashSet<InstallationId>, AuthorityError>;

	/// The record of `installation`, encrypted under this seed as the apps
	/// encrypt it. Fails without a session.
	fn encrypt_installation_record(
		&self,
		installation: InstallationId,
	) -> Result<Vec<u8>, AuthorityError>;

	/// Signs as the account that owns the records, which also pays for them.
	/// Fails without a session.
	fn data_store_signer(&self) -> Result<Sr25519Signer, AuthorityError>;
}

/// Why the registered installations could not be read.
#[derive(Debug, thiserror::Error)]
pub enum RegistryReadError {
	/// The seed's keys are not available.
	#[error(transparent)]
	Keys(#[from] AuthorityError),
	/// The chain could not be reached.
	#[error(transparent)]
	Connection(#[from] RuntimeFailure),
	/// The time of the finalized block could not be read.
	#[error(transparent)]
	BlockTime(#[from] StorageWatchError),
	/// The contract read failed.
	#[error("reading the installation registry failed: {0}")]
	Read(#[from] EvmContractError),
	/// The contract returned something other than a list of records.
	#[error("the installation registry returned malformed data, expected an ABI `bytes[]`: {0}")]
	Malformed(alloy_sol_types::Error),
}

/// The installations the session's seed registered in the `AccountDataStore`
/// contract on one chain.
pub struct RegisteredInstallations {
	chain: ChainAccess,
	contract: [u8; 20],
	keys: Weak<dyn DataStoreKeys>,
}

impl RegisteredInstallations {
	/// The seed's installations in the contract at `contract` on `chain`,
	/// decrypted with `keys` while they are alive.
	pub fn new(chain: ChainAccess, contract: [u8; 20], keys: Weak<dyn DataStoreKeys>) -> Self {
		Self { chain, contract, keys }
	}

	/// The address of the contract the installations are read from.
	pub fn contract(&self) -> [u8; 20] {
		self.contract
	}

	/// The finalized block of this moment. Its time tells whether the node is up to date.
	pub async fn read_finalized_block(&self) -> Result<TimedBlock, RegistryReadError> {
		let ChainAccess { runtime, genesis } = &self.chain;
		let hash = runtime.finalized_block(*genesis).await?.hash;
		let time = read_block_time(runtime, *genesis, hash).await?;
		Ok(TimedBlock { hash, time })
	}

	/// Every installation registered for the session's seed as of the block
	/// `at`. Records the seed cannot decrypt are skipped. Fails without a
	/// session, or when the read fails or returns malformed data.
	pub async fn read_installations(
		&self,
		at: H256,
	) -> Result<HashSet<InstallationId>, RegistryReadError> {
		let keys = upgrade_data_store_keys(&self.keys)?;
		let connection = self.chain.legacy_connection().await?;
		let mut node = RpcClientAtBlock::new(connection.raw_rpc_client, at);
		read_seed_installations(&mut node, &self.contract, &*keys).await
	}
}

/// The keys `keys` points at. Fails once they are dropped.
fn upgrade_data_store_keys(
	keys: &Weak<dyn DataStoreKeys>,
) -> Result<Arc<dyn DataStoreKeys>, AuthorityError> {
	keys.upgrade().ok_or_else(|| AuthorityError::Unavailable {
		reason: "the data store keys were dropped".to_string(),
	})
}

/// The installations in the records the seed of `keys` keeps in `contract`,
/// read through `runtime`, that decrypt under that seed.
async fn read_seed_installations(
	runtime: &mut impl RuntimeApiCaller,
	contract: &[u8; 20],
	keys: &dyn DataStoreKeys,
) -> Result<HashSet<InstallationId>, RegistryReadError> {
	let owner = keys.data_store_owner()?;
	let records = read_encrypted_records(runtime, contract, owner).await?;
	let installations = keys.decrypt_installation_records(&records)?;
	if installations.len() < records.len() {
		tracing::warn!(
			records = records.len(),
			installations = installations.len(),
			"skipped installation records that do not decrypt under this seed or repeat"
		);
	}
	Ok(installations)
}

/// The records `owner` keeps in `contract`, read through `runtime`, in the
/// order the contract lists them.
async fn read_encrypted_records(
	runtime: &mut impl RuntimeApiCaller,
	contract: &[u8; 20],
	owner: [u8; 20],
) -> Result<Vec<Vec<u8>>, RegistryReadError> {
	let call = getCoinageInstallationsCall { owner: owner.into() }.abi_encode();
	let output = EvmContractCaller::read(runtime, contract, &call).await?;
	let records = getCoinageInstallationsCall::abi_decode_returns_validate(&output)
		.map_err(RegistryReadError::Malformed)?;
	Ok(records.into_iter().map(Vec::from).collect())
}

#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod tests;
