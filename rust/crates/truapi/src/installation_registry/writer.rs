//! [`RegistryWriter`]: builds the contract call that adds an installation to the
//! seed's list.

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
		statement_allowance::{self, pgas::read_pgas_balance, rpc::RpcClient},
	},
};

alloy_sol_types::sol! {
	function registerCoinageInstallation(bytes record) external;
}

/// How far the limits of a write are above what its simulation needed, in
/// percent, as in both apps. Other accounts write to the contract between the
/// simulation and the block that includes the write.
const LIMIT_MARGIN_PERCENT: u32 = 20;

/// Whether an account can pay for a write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PayerFunds {
	/// Whether its balance covers the write.
	pub covers_write: bool,
	/// The number of a block that the balance is not older than.
	pub block: u64,
}

/// Writes installations into the contract's list, paid by the account that owns
/// the list.
#[async_trait::async_trait]
pub trait RegistryWriter: Send + Sync {
	/// The account that signs and pays for the writes. Fails without a session.
	fn payer(&self) -> anyhow::Result<AccountId32>;

	/// Whether the payer can pay now for writing `installation` into the list
	/// that `contract` keeps.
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

/// [`RegistryWriter`] over the contract on Asset Hub, paid in PGAS by the seed's
/// `//datastore` account.
pub struct ContractRegistryWriter {
	/// Simulates and signs the calls on Asset Hub.
	pub caller: EvmContractCaller,
	/// Asset Hub, where the payer's balance is read.
	pub asset_hub: ChainAccess,
	/// The seed's keys, for as long as the signing host lives.
	pub keys: Weak<dyn DataStoreKeys>,
}

impl ContractRegistryWriter {
	/// The number of the best block of Asset Hub.
	async fn read_best_block(&self) -> anyhow::Result<u64> {
		let connection = self.asset_hub.legacy_connection().await?;
		let header = connection.methods.chain_get_header(None).await?;
		Ok(header.context("the node has no best block")?.number)
	}

	/// The PGAS that `payer` holds now.
	async fn read_balance(&self, payer: &AccountId32) -> anyhow::Result<u128> {
		let connection = self.asset_hub.legacy_connection().await?;
		let rpc = RpcClient::new(connection.raw_rpc_client);
		let metadata = statement_allowance::fetch_metadata(&rpc).await?;
		let balance = read_pgas_balance(&rpc, &metadata, &payer.0).await?;
		Ok(balance.unwrap_or(0))
	}

	/// Whether the balance of the payer covers the write of `installation` now.
	async fn covers_write(
		&self,
		contract: [u8; 20],
		installation: InstallationId,
	) -> anyhow::Result<bool> {
		let signer = upgrade_data_store_keys(&self.keys)?.data_store_signer()?;
		let balance = self.read_balance(&signer.account_id()).await?;
		if balance == 0 {
			return Ok(false);
		}
		let prepared = match self.prepare_write(&signer, contract, installation).await {
			Ok(prepared) => prepared,
			// The simulation reserves the storage deposit from the payer, so it
			// ends in a dispatch error when the balance does not cover it.
			Err(WriteError::Contract(EvmContractError::Dispatch { .. })) => return Ok(false),
			Err(error) => return Err(error.into()),
		};
		Ok(balance >= prepared.required_balance().await?)
	}

	/// The simulated call that writes `installation`, with its limits raised by
	/// [`LIMIT_MARGIN_PERCENT`].
	async fn prepare_write<'a>(
		&'a self,
		signer: &'a Sr25519Signer,
		contract: [u8; 20],
		installation: InstallationId,
	) -> Result<PreparedEvmTransaction<'a>, WriteError> {
		let keys = upgrade_data_store_keys(&self.keys).map_err(WriteError::Keys)?;
		let record = keys.encrypt_installation_record(installation).map_err(WriteError::Keys)?;
		let call = registerCoinageInstallationCall { record: record.into() }.abi_encode();
		let prepared = self.caller.dry_run(signer, &contract, &call).await?;
		Ok(prepared.with_limit_margin(LIMIT_MARGIN_PERCENT))
	}
}

/// Why the call that writes an installation could not be prepared.
#[derive(Debug, thiserror::Error)]
enum WriteError {
	/// The seed's keys are not available.
	#[error(transparent)]
	Keys(AuthorityError),
	/// The simulation of the call failed.
	#[error(transparent)]
	Contract(#[from] EvmContractError),
}

#[async_trait::async_trait]
impl RegistryWriter for ContractRegistryWriter {
	fn payer(&self) -> anyhow::Result<AccountId32> {
		Ok(upgrade_data_store_keys(&self.keys)?.data_store_signer()?.account_id())
	}

	async fn read_funds(
		&self,
		contract: [u8; 20],
		installation: InstallationId,
	) -> anyhow::Result<PayerFunds> {
		// Read before the balance, which is then at least as new.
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
		let prepared = self.prepare_write(&signer, contract, installation).await?;
		Ok(prepared.sign().await?)
	}
}

#[cfg(test)]
mod tests;
