//! The writes of installations as durable transactions.
//!
//! A write is the contract call that adds one installation to the list of one contract.
//! [`store_write`] stores it as a durable transaction, and the engine sends it. When that
//! transaction has failed, the next app start stores the same write again as another
//! transaction, which is a new try. All tries of one write are in the same group.

mod oracle;
mod policy;

use std::sync::Arc;

use futures::{StreamExt, stream::BoxStream};
use parity_scale_codec::{Decode, Encode};
use rusqlite::Connection;
use subxt::utils::H256;

use self::{oracle::ContractListOracle, policy::RegistryWritePolicy};
use super::{RegisteredInstallations, RegistryCallBuilder};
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
	/// Builds the contract calls of the writes.
	pub call_builder: Arc<dyn RegistryCallBuilder>,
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
	let RegistryDomainDeps { db, genesis, call_builder, registered, host } = deps;
	let oracle = Arc::new(ContractListOracle::new(registered));
	let policy = Arc::new(RegistryWritePolicy::new(db, call_builder, host));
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
/// [`with_installation_registry`].
///
/// `claim` is the PGAS claim that pays for the write, and none when the payer can afford
/// it already. The engine starts to build the write once the claim has taken effect or
/// failed.
pub async fn store_write(
	engine: &Arc<DurableTxEngine>,
	write: RegistryWrite,
	claim: Option<DurableTxId>,
) -> Result<(), RegistrationError<StoreWriteError>> {
	let group = Some(write.group());
	let request = DurableRequest::deferred_in(registry_domain(), group, move |tx| {
		if has_open_or_successful_write(tx, &write)? {
			return Err(StoreWriteError::AlreadyStored);
		}
		let depends_on = claim.into_iter().map(TransactionDependency::new).collect();
		Ok(vec![DeferredSubmission { params: PolicyParams(write.encode()), depends_on }])
	});
	engine.execute_with(request, |_, _| Ok(())).await?;
	Ok(())
}

/// Whether the ledger holds a try of `write` that has not failed.
pub fn has_open_or_successful_write(
	conn: &Connection,
	write: &RegistryWrite,
) -> Result<bool, DbError> {
	let writes = durable::group(conn, &registry_domain(), &write.group())?;
	Ok(writes
		.iter()
		.any(|stored| !matches!(stored.status, DurableTxStatus::Failure(_))))
}

/// Whether `write` succeeded for good.
pub fn is_registered(conn: &Connection, write: &RegistryWrite) -> Result<bool, DbError> {
	let writes = durable::group(conn, &registry_domain(), &write.group())?;
	Ok(has_final_success(&writes))
}

/// [`is_registered`] now and after every commit that changes the answer.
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
