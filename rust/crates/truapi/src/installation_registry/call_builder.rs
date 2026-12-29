//! [`RegistryCallBuilder`]: builds the contract call that adds an installation to the
//! seed's list, and says whether the account that pays for the call can afford it.

use std::sync::Weak;

use alloy_sol_types::SolCall;
use anyhow::Context;
use subxt::{tx::Signer, utils::AccountId32};

use super::{DataStoreKeys, upgrade_data_store_keys};
use crate::{
	chain::{EvmContractCaller, EvmContractError, MortalExtrinsic, PreparedEvmTransaction},
	chain_runtime::ChainAccess,
	host_internal::extrinsic::Sr25519Signer,
	installation::InstallationId,
	runtime::{
		AuthorityError,
		statement_allowance::{self, extension::Metadata, pgas::read_pgas_balance, rpc::RpcClient},
	},
};

alloy_sol_types::sol! {
	function registerCoinageInstallation(bytes record) external;
}

/// How far the limits of a call are above what its simulation needed, in percent. Other
/// accounts write to the contract between the simulation and the block that includes the
/// call, and it can need a little more then.
const LIMIT_MARGIN_PERCENT: u32 = 20;

/// Whether the paying account can afford a write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PayerFunds {
	/// Whether its balance covers the write.
	pub covers_write: bool,
	/// The balance was read at this block or at a later one.
	pub block: u64,
}

/// Builds the calls that write installations into the contract's list. The account that
/// owns the list signs them and pays for them.
#[async_trait::async_trait]
pub trait RegistryCallBuilder: Send + Sync {
	/// The account that owns the list. Fails without a session.
	fn payer(&self) -> anyhow::Result<AccountId32>;

	/// Whether the payer can afford now to write `installation` into the list that
	/// `contract` keeps. Fails when that is not known, for example without a connection.
	async fn read_funds(
		&self,
		contract: [u8; 20],
		installation: InstallationId,
	) -> anyhow::Result<PayerFunds>;

	/// Builds the write of `installation` into the list that `contract` keeps.
	/// Fails while the call would fail on chain.
	async fn build_write(
		&self,
		contract: [u8; 20],
		installation: InstallationId,
	) -> anyhow::Result<MortalExtrinsic>;
}

/// [`RegistryCallBuilder`] over the contract on Asset Hub, paid in PGAS by the seed's
/// `//datastore` account.
pub struct ContractRegistryCallBuilder {
	/// Simulates and signs the calls.
	caller: EvmContractCaller,
	asset_hub: ChainAccess,
	keys: Weak<dyn DataStoreKeys>,
}

impl ContractRegistryCallBuilder {
	/// A builder of calls through `caller` on `asset_hub`, where it also reads the payer's
	/// balance. It works as long as the signing host keeps `keys` alive.
	pub fn new(
		caller: EvmContractCaller,
		asset_hub: ChainAccess,
		keys: Weak<dyn DataStoreKeys>,
	) -> Self {
		Self { caller, asset_hub, keys }
	}

	/// The number of the best block of Asset Hub.
	async fn read_best_block(&self) -> anyhow::Result<u64> {
		let connection = self.asset_hub.legacy_connection().await?;
		let header = connection.methods.chain_get_header(None).await?;
		Ok(header.context("the node has no best block")?.number)
	}

	/// Whether the balance of the payer covers the write of `installation` now: its
	/// storage deposit and its fee.
	async fn covers_write(
		&self,
		contract: [u8; 20],
		installation: InstallationId,
	) -> anyhow::Result<bool> {
		let signer = upgrade_data_store_keys(&self.keys)?.data_store_signer()?;
		let connection = self.asset_hub.legacy_connection().await?;
		let rpc = RpcClient::new(connection.raw_rpc_client);
		let metadata = statement_allowance::fetch_metadata(&rpc).await?;
		let balance = read_pgas_balance(&rpc, &metadata, &signer.account_id().0).await?;
		// An account without PGAS can pay for nothing, so the simulation is not needed.
		let Some(balance) = balance.filter(|balance| *balance > 0) else { return Ok(false) };
		match self.simulate_write(&signer, contract, installation).await {
			Ok(prepared) => Ok(balance >= prepared.required_balance().await?),
			Err(error) if is_deposit_uncovered(&error, &metadata)? => Ok(false),
			Err(error) => Err(error.into()),
		}
	}

	/// The simulated call that writes `installation`, with its limits raised by
	/// [`LIMIT_MARGIN_PERCENT`].
	async fn simulate_write<'a>(
		&'a self,
		signer: &'a Sr25519Signer,
		contract: [u8; 20],
		installation: InstallationId,
	) -> Result<PreparedEvmTransaction<'a>, SimulationError> {
		let keys = upgrade_data_store_keys(&self.keys)?;
		let record = keys.encrypt_installation_record(installation)?;
		let call = registerCoinageInstallationCall { record: record.into() }.abi_encode();
		let prepared = self.caller.dry_run(signer, &contract, &call).await?;
		Ok(prepared.with_limit_margin(LIMIT_MARGIN_PERCENT))
	}
}

/// Why the call that writes an installation could not be simulated.
#[derive(Debug, thiserror::Error)]
enum SimulationError {
	/// The seed's keys are not available.
	#[error(transparent)]
	Keys(#[from] AuthorityError),
	/// The simulation of the call failed.
	#[error(transparent)]
	Contract(#[from] EvmContractError),
}

/// Whether the simulation failed because the payer cannot cover the storage deposit, which
/// the simulation reserves. Any other error says nothing about the balance.
fn is_deposit_uncovered(error: &SimulationError, metadata: &Metadata) -> anyhow::Result<bool> {
	let SimulationError::Contract(error) = error else { return Ok(false) };
	let uncovered_deposit = metadata.error_indices("Revive", "StorageDepositNotEnoughFunds")?;
	Ok(error.is_module_error(uncovered_deposit))
}

#[async_trait::async_trait]
impl RegistryCallBuilder for ContractRegistryCallBuilder {
	fn payer(&self) -> anyhow::Result<AccountId32> {
		Ok(upgrade_data_store_keys(&self.keys)?.data_store_signer()?.account_id())
	}

	async fn read_funds(
		&self,
		contract: [u8; 20],
		installation: InstallationId,
	) -> anyhow::Result<PayerFunds> {
		// The block is read first, so the balance is never older than it.
		let block = self.read_best_block().await?;
		let covers_write = self.covers_write(contract, installation).await?;
		Ok(PayerFunds { covers_write, block })
	}

	async fn build_write(
		&self,
		contract: [u8; 20],
		installation: InstallationId,
	) -> anyhow::Result<MortalExtrinsic> {
		let signer = upgrade_data_store_keys(&self.keys)?.data_store_signer()?;
		let prepared = self.simulate_write(&signer, contract, installation).await?;
		Ok(prepared.sign().await?)
	}
}

#[cfg(test)]
mod tests;
