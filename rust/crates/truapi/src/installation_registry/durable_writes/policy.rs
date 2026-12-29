//! [`RegistryWritePolicy`]: builds a stored write, and builds it again after
//! every failure.

use std::{collections::HashMap, sync::Arc};

use super::RegistryWrite;
use crate::{
	durable::{
		DeferredDurableTx, DurableTxEntry, DurableTxId, GiveUpReason, PolicyError, PolicyParams,
		Preparation, SubmissionPolicy, VerdictFailureKind, WaitCondition,
	},
	installation::InstallationProvider,
	installation_registry::RegistryCallBuilder,
};

/// Builds the writes while this installation is the active one.
pub struct RegistryWritePolicy {
	call_builder: Arc<dyn RegistryCallBuilder>,
	host: Arc<dyn InstallationProvider>,
}

impl RegistryWritePolicy {
	/// A policy that builds through `call_builder`.
	pub fn new(
		call_builder: Arc<dyn RegistryCallBuilder>,
		host: Arc<dyn InstallationProvider>,
	) -> Self {
		Self { call_builder, host }
	}

	/// Builds `stored`. A write that cannot be built now waits, for example without a
	/// connection, or while the node does not show the claimed PGAS.
	async fn prepare_write(&self, stored: &DeferredDurableTx) -> Preparation {
		let Some(write) = RegistryWrite::from_params(&stored.plan.params) else {
			tracing::error!(id = stored.id.0, "a stored installation registration does not decode");
			return Preparation::GiveUp(GiveUpReason::default());
		};
		match self.call_builder.build_write(write.contract, write.installation).await {
			Ok(extrinsic) => Preparation::Ready { extrinsic, params: None },
			Err(error) => {
				tracing::warn!(%error, "the installation registration is not built yet");
				ask_again()
			},
		}
	}
}

#[async_trait::async_trait]
impl SubmissionPolicy for RegistryWritePolicy {
	/// Every failed attempt is built again, unless the stored write does not decode,
	/// because no coin transaction is built before the registration.
	fn can_retry(&self, _: &DurableTxEntry, params: &PolicyParams, _: VerdictFailureKind) -> bool {
		RegistryWrite::from_params(params).is_some()
	}

	/// Leaves every write waiting while another installation is the active one. It
	/// must not register itself next to the one that replaced it.
	async fn prepare(
		&self,
		batch: &[DeferredDurableTx],
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError> {
		if self.host.require_active().is_err() {
			return Ok(batch.iter().map(|stored| (stored.id, ask_again())).collect());
		}
		let mut answers = HashMap::new();
		for stored in batch {
			answers.insert(stored.id, self.prepare_write(stored).await);
		}
		Ok(answers)
	}
}

fn ask_again() -> Preparation {
	Preparation::Wait(WaitCondition::AskAgain)
}
