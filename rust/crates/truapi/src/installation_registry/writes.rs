//! The writes of installations as durable transactions, one group for each
//! installation and contract.

mod oracle;
mod policy;

use std::sync::Arc;

use futures::{StreamExt, stream::BoxStream};
use parity_scale_codec::{Decode, Encode};
use rusqlite::Connection;
use subxt::utils::H256;

use self::{oracle::ContractListOracle, policy::RegistryWritePolicy};
use super::{RegisteredInstallations, RegistryWriter};
use crate::{
	durable::{
		self, DeferredSubmission, DomainId, DurableRegistry, DurableRequest, DurableTxEngine,
		DurableTxId, DurableTxState, DurableTxStatus, GroupId, PolicyParams, RegistrationError,
		TransactionDependency,
	},
	installation::{InstallationId, InstallationProvider},
	store::{Db, DbError},
};

/// The write of one installation into the list that one contract keeps. The
/// ledger stores it as the parameters of the transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct RegistryWrite {
	/// The installation.
	pub installation: InstallationId,
	/// The address of the contract.
	pub contract: [u8; 20],
}

impl RegistryWrite {
	/// The group of the write. A new contract address gives a new group, so the
	/// installation is registered there again.
	pub fn group(&self) -> GroupId {
		let (installation, contract) =
			(hex::encode(self.installation.0), hex::encode(self.contract));
		GroupId::new(format!("installation:{installation}:{contract}"))
	}

	/// The write that `params` hold, or none when they do not decode.
	fn from_params(params: &PolicyParams) -> Option<Self> {
		Self::decode(&mut params.0.as_slice()).ok()
	}
}

/// The durable domain of the writes.
fn registry_domain() -> DomainId {
	DomainId::new("installation-registry")
}

/// What the domain of the writes runs on.
pub struct RegistryDomainDeps {
	/// The core database, which holds the ledger.
	pub db: Db,
	/// Asset Hub's genesis.
	pub genesis: H256,
	/// Builds the writes.
	pub writer: Arc<dyn RegistryWriter>,
	/// The contract's list, which proves that a write succeeded.
	pub registered: Arc<RegisteredInstallations>,
	/// Says whether this installation is the active one.
	pub host: Arc<dyn InstallationProvider>,
}

/// `registry` with the domain of the contract writes.
///
/// The contract only appends, and only the seed's own account writes its list.
/// So the list proves a write even when no node has its block any more.
pub fn with_installation_registry(
	registry: DurableRegistry,
	deps: RegistryDomainDeps,
) -> DurableRegistry {
	let RegistryDomainDeps { db, genesis, writer, registered, host } = deps;
	let oracle = Arc::new(ContractListOracle::new(registered));
	let policy = Arc::new(RegistryWritePolicy::new(db, writer, host));
	registry.with_domain(registry_domain(), genesis, oracle, policy)
}

/// Why a write was not stored.
#[derive(Debug, thiserror::Error)]
pub enum StoreWriteError {
	/// The ledger holds a write of the same installation into the same contract
	/// that is open or succeeded.
	#[error("the ledger already holds this registration")]
	AlreadyStored,
	/// The ledger could not be read.
	#[error("the stored registrations could not be read: {0}")]
	Ledger(#[from] DbError),
}

/// Stores `write` in the ledger of `engine`, which must serve
/// [`with_installation_registry`]. It is built once `claim`, which pays for it,
/// has taken effect or failed, and at once without one.
pub async fn store_write(
	engine: &Arc<DurableTxEngine>,
	write: RegistryWrite,
	claim: Option<DurableTxId>,
) -> Result<(), RegistrationError<StoreWriteError>> {
	let group = Some(write.group());
	let request = DurableRequest::deferred_in(registry_domain(), group, move |tx| {
		if is_write_stored(tx, &write)? {
			return Err(StoreWriteError::AlreadyStored);
		}
		let depends_on = claim.into_iter().map(TransactionDependency::new).collect();
		Ok(vec![DeferredSubmission { params: PolicyParams(write.encode()), depends_on }])
	});
	engine.execute_with(request, |_, _| Ok(())).await?;
	Ok(())
}

/// Whether the ledger holds `write`, open or succeeded.
pub fn is_write_stored(conn: &Connection, write: &RegistryWrite) -> Result<bool, DbError> {
	let writes = durable::group(conn, &registry_domain(), &write.group())?;
	Ok(writes
		.iter()
		.any(|stored| !matches!(stored.status, DurableTxStatus::Failure(_))))
}

/// Whether `installation` is registered for good in the list that `contract`
/// keeps.
pub fn is_registered(
	conn: &Connection,
	installation: InstallationId,
	contract: [u8; 20],
) -> Result<bool, DbError> {
	let write = RegistryWrite { installation, contract };
	let writes = durable::group(conn, &registry_domain(), &write.group())?;
	Ok(has_final_success(&writes))
}

/// [`is_registered`] for `write`, now and after every commit that changes it.
pub fn observe_registered(
	engine: &DurableTxEngine,
	write: &RegistryWrite,
) -> BoxStream<'static, Result<bool, DbError>> {
	let writes = engine.observe_group(&registry_domain(), &write.group());
	writes.map(|writes| writes.map(|writes| has_final_success(&writes))).boxed()
}

fn has_final_success(writes: &[DurableTxState]) -> bool {
	writes
		.iter()
		.any(|write| matches!(write.status, DurableTxStatus::FinalizedSuccess { .. }))
}

#[cfg(test)]
mod tests;
