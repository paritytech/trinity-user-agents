//! [`RegistryCallBuilder`]: builds the contract call that adds an installation to the
//! seed's list, and says which account pays for it.

use std::sync::Weak;

use alloy_sol_types::SolCall;
use subxt::{tx::Signer, utils::AccountId32};

use super::{DataStoreKeys, upgrade_data_store_keys};
use crate::{
	chain::{EvmContractCaller, MortalExtrinsic},
	installation::InstallationId,
};

alloy_sol_types::sol! {
	function registerCoinageInstallation(bytes record) external;
}

/// How far the limits of a call are above what its simulation needed, in percent. Other
/// accounts write to the contract between the simulation and the block that includes the
/// call, and it can need a little more then.
const LIMIT_MARGIN_PERCENT: u32 = 20;

/// Builds the calls that write installations into the contract's list. The account that
/// owns the list signs them and pays for them.
#[async_trait::async_trait]
pub trait RegistryCallBuilder: Send + Sync {
	/// The account that owns the list. Fails without a session.
	fn payer(&self) -> anyhow::Result<AccountId32>;

	/// Builds the write of `installation` into the list that `contract` keeps.
	/// Fails while the call would fail on chain, for example because the payer has too
	/// little PGAS.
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
	keys: Weak<dyn DataStoreKeys>,
}

impl ContractRegistryCallBuilder {
	/// A builder of calls through `caller`, which has to call Asset Hub. It works as long as
	/// the signing host keeps `keys` alive.
	pub fn new(caller: EvmContractCaller, keys: Weak<dyn DataStoreKeys>) -> Self {
		Self { caller, keys }
	}
}

#[async_trait::async_trait]
impl RegistryCallBuilder for ContractRegistryCallBuilder {
	fn payer(&self) -> anyhow::Result<AccountId32> {
		Ok(upgrade_data_store_keys(&self.keys)?.data_store_signer()?.account_id())
	}

	async fn build_write(
		&self,
		contract: [u8; 20],
		installation: InstallationId,
	) -> anyhow::Result<MortalExtrinsic> {
		let keys = upgrade_data_store_keys(&self.keys)?;
		let signer = keys.data_store_signer()?;
		let record = keys.encrypt_installation_record(installation)?;
		let call = registerCoinageInstallationCall { record: record.into() }.abi_encode();
		let prepared = self.caller.dry_run(&signer, &contract, &call).await?;
		Ok(prepared.with_limit_margin(LIMIT_MARGIN_PERCENT).sign().await?)
	}
}

#[cfg(test)]
mod tests;
