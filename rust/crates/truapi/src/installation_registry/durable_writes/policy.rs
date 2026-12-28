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
	installation_registry::RegistryCallBuilder,
	store::{Db, DbError},
};

/// Builds the writes while this installation is the active one.
pub struct RegistryWritePolicy {
	db: Db,
	call_builder: Arc<dyn RegistryCallBuilder>,
	host: Arc<dyn InstallationProvider>,
}

impl RegistryWritePolicy {
	/// A policy that builds through `call_builder`, and reads from `db` whether the
	/// claims that pay for the writes are final.
	pub fn new(
		db: Db,
		call_builder: Arc<dyn RegistryCallBuilder>,
		host: Arc<dyn InstallationProvider>,
	) -> Self {
		Self { db, call_builder, host }
	}

	/// The answer for `stored`. A write that cannot be built now waits, for example
	/// without a connection, or while the contract refuses the call.
	async fn answer(&self, stored: &DeferredDurableTx) -> Preparation {
		let Some(write) = RegistryWrite::from_params(&stored.plan.params) else {
			tracing::error!(id = stored.id.0, "a stored installation registration does not decode");
			return give_up();
		};
		match self.decide_preparation(write, stored).await {
			Ok(preparation) => preparation,
			Err(error) => {
				tracing::warn!(%error, "the installation registration is not built yet");
				ask_again()
			},
		}
	}

	/// Builds `write` when its payer can afford it. Otherwise waits as long as the balance
	/// can still change, and gives the write up after that. Fails when the balance cannot
	/// be read or the call cannot be built now.
	async fn decide_preparation(
		&self,
		write: RegistryWrite,
		stored: &DeferredDurableTx,
	) -> anyhow::Result<Preparation> {
		let RegistryWrite { installation, contract } = write;
		let funds = self.call_builder.read_funds(contract, installation).await?;
		if funds.covers_write {
			let extrinsic = self.call_builder.build_write(contract, installation).await?;
			return Ok(Preparation::Ready { extrinsic, params: None });
		}
		if self.can_claim_still_change_balance(stored, funds.block).await? {
			return Ok(ask_again());
		}
		tracing::error!(
			"the installation is not registered, because its account cannot pay. The next app start tries again"
		);
		Ok(give_up())
	}

	/// Whether a claim that pays for `stored` can still change the balance, which was read
	/// at `block`.
	///
	/// The engine asks for the write already when a best block holds the claim. A
	/// reorganisation can drop that block, so the claim has to be final. A node that still
	/// syncs can show the balance from before the claim, so `block` must not be below the
	/// block of the claim.
	async fn can_claim_still_change_balance(
		&self,
		stored: &DeferredDurableTx,
		block: u64,
	) -> Result<bool, DbError> {
		let claims: Vec<DurableTxId> = stored.dependencies.iter().map(|claim| claim.id).collect();
		let read = self.db.read(move |conn| {
			claims.into_iter().map(|claim| durable::status(conn, claim)).collect()
		});
		let statuses: Vec<Option<DurableTxStatus>> = read.await?;
		let is_settled = |status: DurableTxStatus| {
			let is_shown_at_block =
				status.success_block().is_none_or(|success| success.number <= block);
			status.is_final() && is_shown_at_block
		};
		// A claim without a status is not in the ledger, so it pays for nothing.
		let mut known_statuses = statuses.into_iter().flatten();
		Ok(known_statuses.any(|status| !is_settled(status)))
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
