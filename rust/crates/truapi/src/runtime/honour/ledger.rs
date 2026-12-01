//! Honour votes and clears through the durable engine.
//!
//! [`with_honour`] serves the domain, and [`HonourLedger`] registers each
//! vote or clear the user confirmed and reports its status. A product's
//! votes and clears on one subject form one group, keyed by the product and
//! the user's subject alias, so the status of one user never shows for
//! another on the same device.

use std::{collections::HashMap, sync::Arc};

use futures::{StreamExt, stream::BoxStream};
use parity_scale_codec::{Decode, Encode};
use subxt::utils::H256;
use tracing::error;
use truapi::latest::{HonourAction, HonourFailure, HostHonourStatusSubscribeItem};

use super::Reservation;
use crate::{
	ProductId,
	chain::MortalExtrinsic,
	durable::{
		self, DeferredDurableTx, DomainId, DurableRegistry, DurableRequest, DurableSubmission,
		DurableTxEngine, DurableTxEntry, DurableTxFailureKind, DurableTxId, DurableTxState,
		DurableTxStatus, GroupId, PolicyError, PolicyParams, Preparation, RegistrationError,
		SubmissionPlan, SubmissionPolicy, Unobservable, VerdictFailureKind,
	},
	store::DbError,
};

/// The durable domain Honour votes and clears are registered under.
fn honour_domain() -> DomainId {
	DomainId::new("honour")
}

/// `registry` with the Honour domain on the People chain with `genesis`.
///
/// The engine decides each vote or clear by finding its extrinsic in a
/// block. A failed one is final: a new attempt needs a new confirmation.
pub fn with_honour(registry: DurableRegistry, genesis: H256) -> DurableRegistry {
	registry.with_domain(honour_domain(), genesis, Arc::new(Unobservable), Arc::new(NoRetries))
}

/// What the ledger records about a vote or clear.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HonourRecord {
	/// What it does.
	pub action: HonourAction,
	/// The user's alias of the point it uses.
	pub point_alias: [u8; 32],
	/// The user's alias of the subject it is on.
	pub subject_alias: [u8; 32],
}

/// Why a vote or clear was not registered. Nothing was written.
#[derive(Debug, thiserror::Error)]
pub enum RegisterError {
	/// Another vote or clear on the subject or its point awaits a verdict.
	#[error("another Honour vote or clear on the subject or its point awaits a verdict")]
	InProgress,
	/// The ledger could not be read or written.
	#[error("the Honour ledger failed: {0}")]
	Ledger(String),
}

/// Registers votes and clears with the durable engine and reports their
/// status.
#[derive(Clone)]
pub struct HonourLedger {
	engine: Arc<DurableTxEngine>,
}

impl HonourLedger {
	/// Votes and clears registered with `engine`, which must serve
	/// [`with_honour`].
	pub fn new(engine: Arc<DurableTxEngine>) -> Self {
		Self { engine }
	}

	/// The point and subject aliases of every vote and clear that awaits a
	/// verdict.
	pub async fn in_progress(&self) -> Result<Vec<Reservation>, DbError> {
		let entries = self.engine.undecided(&honour_domain()).await?;
		Ok(reservations(&entries))
	}

	/// Whether the latest vote or clear of `product` on the subject whose
	/// alias is `subject_alias` has no final status.
	pub async fn is_pending(
		&self,
		product: &ProductId,
		subject_alias: &[u8; 32],
	) -> Result<bool, DbError> {
		let states = self.engine.group(&honour_domain(), &group(product, subject_alias)).await?;
		Ok(states.last().is_some_and(|state| !state.status.is_final()))
	}

	/// Registers `extrinsic`, which does what `record` says for `product`, and
	/// submits it. Refuses with [`RegisterError::InProgress`] when another vote
	/// or clear on the same subject or point awaits a verdict, checked in the
	/// registration write.
	pub async fn register(
		&self,
		product: &ProductId,
		record: HonourRecord,
		extrinsic: MortalExtrinsic,
	) -> Result<(), RegisterError> {
		let group = group(product, &record.subject_alias);
		let reservation = Reservation::from(&record);
		let plan = SubmissionPlan { params: PolicyParams(record.encode()) };
		let submission = DurableSubmission { extrinsic, plan: Some(plan) };
		let request = DurableRequest::presigned(honour_domain(), Some(group), vec![submission])
			.map_err(|error| RegisterError::Ledger(error.to_string()))?;
		let refuse_conflict = move |tx: &rusqlite::Transaction<'_>, ids: &[DurableTxId]| {
			let entries = durable::undecided_entries(tx, &honour_domain())
				.map_err(|error| RegisterError::Ledger(error.to_string()))?;
			let others = entries.into_iter().filter(|entry| !ids.contains(&entry.id));
			let conflicts = reservations(&others.collect::<Vec<_>>()).iter().any(|other| {
				other.point_alias == reservation.point_alias ||
					other.subject_alias == reservation.subject_alias
			});
			if conflicts { Err(RegisterError::InProgress) } else { Ok(()) }
		};
		match self.engine.execute_with(request, refuse_conflict).await {
			Ok(_) => Ok(()),
			Err(RegistrationError::Hook(error)) => Err(error),
			Err(error) => Err(RegisterError::Ledger(error.to_string())),
		}
	}

	/// The status of the latest vote or clear of `product` on the subject
	/// whose alias is `subject_alias`, now and after every change.
	pub fn observe(
		&self,
		product: &ProductId,
		subject_alias: &[u8; 32],
	) -> BoxStream<'static, Result<HostHonourStatusSubscribeItem, DbError>> {
		self.engine
			.observe_group(&honour_domain(), &group(product, subject_alias))
			.map(|states| states.map(|states| status(states.last())))
			.boxed()
	}
}

/// The group of `product`'s votes and clears on the subject whose alias is
/// `subject_alias`.
fn group(product: &ProductId, subject_alias: &[u8; 32]) -> GroupId {
	GroupId::new(format!("{}/{}", product.as_str(), hex::encode(subject_alias)))
}

impl From<&HonourRecord> for Reservation {
	fn from(record: &HonourRecord) -> Self {
		Self { point_alias: record.point_alias, subject_alias: record.subject_alias }
	}
}

fn reservations(entries: &[DurableTxEntry]) -> Vec<Reservation> {
	entries
		.iter()
		.filter_map(|entry| record(entry.id, entry.plan.as_ref()))
		.map(|record| Reservation::from(&record))
		.collect()
}

/// The record of transaction `id`, whose plan the ledger wrote.
fn record(id: DurableTxId, plan: Option<&SubmissionPlan>) -> Option<HonourRecord> {
	let decoded = plan.map(|plan| HonourRecord::decode(&mut &plan.params.0[..]));
	match decoded {
		Some(Ok(record)) => Some(record),
		Some(Err(decode)) => {
			error!(?id, %decode, "Honour ledger row has params that do not decode");
			None
		},
		None => {
			error!(?id, "Honour ledger row has no params");
			None
		},
	}
}

fn status(state: Option<&DurableTxState>) -> HostHonourStatusSubscribeItem {
	let Some(state) = state else {
		return HostHonourStatusSubscribeItem::None;
	};
	let Some(HonourRecord { action, .. }) = record(state.id, state.plan.as_ref()) else {
		return HostHonourStatusSubscribeItem::None;
	};
	match state.status {
		DurableTxStatus::PendingSubmission | DurableTxStatus::Pending => {
			HostHonourStatusSubscribeItem::Pending { action }
		},
		DurableTxStatus::PendingSuccess { .. } => HostHonourStatusSubscribeItem::InBlock { action },
		DurableTxStatus::FinalizedSuccess { .. } => HostHonourStatusSubscribeItem::Done { action },
		DurableTxStatus::Failure(kind) => {
			let reason = match kind {
				DurableTxFailureKind::Expired => HonourFailure::Expired,
				DurableTxFailureKind::DispatchFailed => HonourFailure::DispatchFailed,
				// Nothing abandons a transaction of this domain: it has no
				// dependencies and its policy never builds one.
				DurableTxFailureKind::Rejected | DurableTxFailureKind::Abandoned => {
					HonourFailure::Rejected
				},
			};
			HostHonourStatusSubscribeItem::Failed { action, reason }
		},
	}
}

/// The policy of a domain whose transactions are all presigned: a failure
/// is final.
struct NoRetries;

#[async_trait::async_trait]
impl SubmissionPolicy for NoRetries {
	fn can_retry(&self, _: &DurableTxEntry, _: &PolicyParams, _: VerdictFailureKind) -> bool {
		false
	}

	async fn prepare(
		&self,
		batch: &[DeferredDurableTx],
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError> {
		Ok(batch.iter().map(|deferred| (deferred.id, Preparation::GiveUp)).collect())
	}
}

#[cfg(test)]
mod tests;
