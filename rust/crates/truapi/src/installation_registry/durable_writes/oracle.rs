//! [`ContractListOracle`]: proves a write by the list the contract keeps.

use std::{collections::HashSet, sync::Arc};

use subxt::utils::H256;

use super::RegistryWrite;
use crate::{
	chain::Heads,
	chain_runtime::RuntimeFailure,
	durable::{CompletionOracle, DurableTxEntry, HeadKind, PassScope},
	installation::InstallationId,
	installation_registry::RegisteredInstallations,
};

/// Reads the contract's list at both heads of a pass.
pub struct ContractListOracle {
	registered: Arc<RegisteredInstallations>,
}

impl ContractListOracle {
	/// An oracle over the list that `registered` reads.
	pub fn new(registered: Arc<RegisteredInstallations>) -> Self {
		Self { registered }
	}

	/// The installations in the list as of `at`. None when the read fails, so
	/// the list proves nothing and the engine searches the blocks.
	async fn read_list(&self, at: H256) -> Option<HashSet<InstallationId>> {
		let read = self.registered.read_installations(at).await;
		read.inspect_err(|error| {
			tracing::warn!(%error, "the installation registry could not be read");
		})
		.ok()
	}
}

#[async_trait::async_trait]
impl CompletionOracle for ContractListOracle {
	async fn open_pass(
		&self,
		_: &[DurableTxEntry],
		heads: &Heads,
	) -> Result<Box<dyn PassScope>, RuntimeFailure> {
		Ok(Box::new(ListedInstallations {
			contract: self.registered.contract(),
			finalized: self.read_list(heads.finalized.hash).await.unwrap_or_default(),
			best: self.read_list(heads.best.hash).await.unwrap_or_default(),
		}))
	}
}

/// The list of one contract at both heads. A list that could not be read is
/// empty, which proves nothing.
struct ListedInstallations {
	contract: [u8; 20],
	finalized: HashSet<InstallationId>,
	best: HashSet<InstallationId>,
}

impl PassScope for ListedInstallations {
	/// Whether the list names the installation of `tx`. A write into another
	/// contract is not proven, because this list says nothing about it.
	fn proven_completed(&self, tx: &DurableTxEntry, head: HeadKind) -> bool {
		let write = tx.plan.as_ref().and_then(|plan| RegistryWrite::from_params(&plan.params));
		let listed = match head {
			HeadKind::Finalized => &self.finalized,
			HeadKind::Best => &self.best,
		};
		write.is_some_and(|write| {
			write.contract == self.contract && listed.contains(&write.installation)
		})
	}
}
