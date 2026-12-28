//! [`RegistryWritePolicy`]: builds a stored write, and builds it again after
//! every failure.

use std::{collections::HashMap, sync::Arc};

use super::RegistryWrite;
use crate::{
	durable::{
		self, DeferredDurableTx, DurableTxEntry, DurableTxId, DurableTxStatus, GiveUpReason,
		PolicyError, PolicyParams, Preparation, SubmissionPolicy, VerdictFailureKind,
		WaitCondition,
	},
	installation::InstallationProvider,
	installation_registry::RegistryWriter,
	store::{Db, DbError},
};

/// Builds the writes while this installation is the active one.
pub struct RegistryWritePolicy {
	db: Db,
	writer: Arc<dyn RegistryWriter>,
	host: Arc<dyn InstallationProvider>,
}

impl RegistryWritePolicy {
	/// A policy that builds through `writer`, and reads from `db` whether the
	/// claims that pay for the writes are final.
	pub fn new(
		db: Db,
		writer: Arc<dyn RegistryWriter>,
		host: Arc<dyn InstallationProvider>,
	) -> Self {
		Self { db, writer, host }
	}

	/// The answer for `stored`. A write that cannot be built now waits, for example
	/// without a connection, or while the contract refuses the call.
	async fn answer(&self, stored: &DeferredDurableTx) -> Preparation {
		let Some(write) = RegistryWrite::from_params(&stored.plan.params) else {
			tracing::error!(id = stored.id.0, "a stored installation registration does not decode");
			return give_up();
		};
		self.prepare_write(write, stored).await.unwrap_or_else(|error| {
			tracing::warn!(%error, "the installation registration is not built yet");
			ask_again()
		})
	}

	/// The answer for `write`, or why nothing is known about it now.
	async fn prepare_write(
		&self,
		write: RegistryWrite,
		stored: &DeferredDurableTx,
	) -> anyhow::Result<Preparation> {
		let RegistryWrite { installation, contract } = write;
		let funds = self.writer.read_funds(contract, installation).await?;
		if funds.covers_write {
			let extrinsic = self.writer.build_write(contract, installation).await?;
			return Ok(Preparation::Ready { extrinsic, params: None });
		}
		if !self.are_claims_settled(stored, funds.block).await? {
			return Ok(ask_again());
		}
		tracing::error!(
			"the installation is not registered, because its account cannot pay. The next app start tries again"
		);
		Ok(give_up())
	}

	/// Whether every claim that pays for `stored` has its final result, which a
	/// balance read at `block` shows.
	///
	/// A write is released once its claim is in a best block, and a reorganisation
	/// can still drop that block. After the claim is final, a node that still syncs
	/// can show the balance from before it.
	async fn are_claims_settled(
		&self,
		stored: &DeferredDurableTx,
		block: u64,
	) -> Result<bool, DbError> {
		let claims: Vec<DurableTxId> = stored.dependencies.iter().map(|claim| claim.id).collect();
		let read = self.db.read(move |conn| {
			claims.into_iter().map(|claim| durable::status(conn, claim)).collect()
		});
		let statuses: Vec<_> = read.await?;
		let is_visible = |status: &DurableTxStatus| {
			status.success_block().is_none_or(|success| success.number <= block)
		};
		let mut statuses = statuses.into_iter().flatten();
		Ok(statuses.all(|status| status.is_final() && is_visible(&status)))
	}
}

#[async_trait::async_trait]
impl SubmissionPolicy for RegistryWritePolicy {
	/// Every failed attempt is built again, unless the stored write does not decode,
	/// because no coin transaction is built before the registration. Only
	/// [`prepare`](Self::prepare) gives a write up whose account cannot pay.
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
			answers.insert(stored.id, self.answer(stored).await);
		}
		Ok(answers)
	}
}

fn ask_again() -> Preparation {
	Preparation::Wait(WaitCondition::AskAgain)
}

fn give_up() -> Preparation {
	Preparation::GiveUp(GiveUpReason::default())
}
