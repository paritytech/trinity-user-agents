//! Honour votes and clears as the signed-in wallet session:
//! [`WalletAccountHolder::submit_honour`] and
//! [`WalletAccountHolder::honour_status`].

use core::time::Duration;

use futures::{FutureExt, StreamExt};
use tracing::warn;
use truapi::latest::{HonourAction, HostHonourStatusSubscribeItem};

use super::WalletAccountHolder;
use crate::{
	ProductId,
	host_internal::sso_messages::{HonourError, HonourOperation, HonourStatusQuery},
	platform::{HonourNotice, HonourReview, HonourSheet, UserConfirmationReview},
	runtime::{
		authority::{AccountHolder, AccountInvocation, ReviewPrompt},
		honour::{
			BestowCallArgs, ClearCallArgs, ClearPlan, HonourAuthExtension, HonourChain,
			HonourLedger, HonourRecord, HonourRuntime, RegisterError, Subject, UserPoints,
			VotePlan, point_context, subject_context,
		},
		statement_allowance::{
			PersonhoodSigner, StatementAllowanceError, collection::PersonhoodCollection,
			find_including_rings, ring, rpc::RpcError,
		},
	},
};

/// How long a status query waits for a change before it answers with the
/// status the caller has.
const STATUS_WAIT: Duration = Duration::from_secs(60);

impl From<StatementAllowanceError> for HonourError {
	fn from(error: StatementAllowanceError) -> Self {
		warn!(%error, "Honour request failed before its submission");
		match error {
			StatementAllowanceError::Rpc(RpcError::Connect { .. } | RpcError::Request { .. }) => {
				Self::Unreachable
			},
			StatementAllowanceError::Authority(error) => error.into(),
			error => Self::HostFailure { reason: error.to_string() },
		}
	}
}

impl From<HonourNotice> for HonourError {
	fn from(notice: HonourNotice) -> Self {
		match notice {
			HonourNotice::AlreadyVoted => Self::AlreadyVoted,
			HonourNotice::ChangeTooSoon { available_at } => Self::ChangeTooSoon { available_at },
			HonourNotice::NoPointAvailable { available_at } => {
				Self::NoPointAvailable { available_at }
			},
			HonourNotice::NotVoted => Self::NotVoted,
			HonourNotice::ClearTooSoon { available_at } => Self::ClearTooSoon { available_at },
			HonourNotice::InProgress => Self::InProgress,
			HonourNotice::NotEligible => Self::NotEligible,
		}
	}
}

impl WalletAccountHolder {
	/// Submits the vote or clear `operation` asks for with the session's
	/// full-personhood key, after `prompt` showed the user the sheet built
	/// from their points. Returns once the durable engine follows it.
	///
	/// Every error that depends on the user's votes or personhood comes after
	/// `prompt` showed a sheet stating it, so a product cannot probe them.
	pub async fn submit_honour(
		&self,
		invocation: AccountInvocation<'_>,
		operation: HonourOperation,
		prompt: &ReviewPrompt<'_>,
	) -> Result<(), HonourError> {
		let subject =
			Subject::try_new(&operation.subject).map_err(|_| HonourError::InvalidSubject)?;
		let product = calling_product(&invocation)?;
		let people = self.chain_client("Honour", self.services.stack().chains().people).await;
		let people = people.map_err(|error| {
			warn!(%error, "Honour could not open a People chain client");
			HonourError::Unreachable
		})?;
		let metadata = self.services.chain_context.get(&people).await?.metadata;
		let chain = HonourChain::new(people.rpc(), &metadata).ok_or(HonourError::Unsupported)?;
		let ledger = self.honour_ledger()?;
		if operation.action == HonourAction::Clear && chain.runtime == HonourRuntime::WithoutClear {
			return Err(HonourError::Unsupported);
		}
		let signer = self.personhood_signer(invocation.session).await?;
		let alias = |context: [u8; 32]| signer.alias(PersonhoodCollection::People, &context);
		let subject_id = subject.id();
		let subject_alias = alias(subject_context(&subject_id))?;
		if ledger.is_pending(&product, &subject_alias).await.map_err(ledger_failure)? {
			return Err(HonourError::InProgress);
		}

		let review = |sheet| {
			UserConfirmationReview::Honour(HonourReview {
				calling_product_id: product.clone(),
				subject: subject.to_wire(),
				action: operation.action,
				sheet,
			})
		};
		let notify = |reason: HonourNotice| async {
			let _closed = prompt(review(HonourSheet::Notice { reason: reason.clone() })).await;
			Err(HonourError::from(reason))
		};

		let people_only = [PersonhoodCollection::People];
		let rings =
			find_including_rings(people.rpc(), &metadata, &signer, &people_only, u32::MAX).await?;
		let Some(ring) = rings.into_iter().next() else {
			return notify(HonourNotice::NotEligible).await;
		};
		let point_aliases = (0..=u8::MAX)
			.map(|point| alias(point_context(point)))
			.collect::<Result<Vec<_>, _>>()?;
		let stored = chain.points(&point_aliases).await?;
		let points = point_aliases.into_iter().zip(stored).collect::<Vec<_>>();
		let in_progress = ledger.in_progress().await.map_err(ledger_failure)?;
		let user = UserPoints {
			points: &points,
			in_progress: &in_progress,
			now: chain.now().await?,
			freeze: chain.point_freeze,
		};
		let (point, removed) = match operation.action {
			HonourAction::Vote(direction) => {
				match user.plan_vote(&subject_alias, direction, chain.runtime) {
					VotePlan::Cast { point, removed } => (point, removed),
					VotePlan::InProgress => return notify(HonourNotice::InProgress).await,
					VotePlan::AlreadyVoted => return notify(HonourNotice::AlreadyVoted).await,
					VotePlan::ChangeTooSoon { available_at } => {
						return notify(HonourNotice::ChangeTooSoon { available_at }).await;
					},
					VotePlan::NoPointAvailable { available_at } => {
						return notify(HonourNotice::NoPointAvailable { available_at }).await;
					},
				}
			},
			HonourAction::Clear => match user.plan_clear(&subject_alias) {
				ClearPlan::Clear { point, removed } => (point, Some(removed)),
				ClearPlan::InProgress => return notify(HonourNotice::InProgress).await,
				ClearPlan::NotVoted => return notify(HonourNotice::NotVoted).await,
				ClearPlan::ClearTooSoon { available_at } => {
					return notify(HonourNotice::ClearTooSoon { available_at }).await;
				},
			},
		};

		prompt(review(HonourSheet::Confirm { removed })).await?;
		self.require_current_session(invocation.session)?;

		let revision = ring::read_ring_revision(
			people.rpc(),
			&metadata,
			PersonhoodCollection::People,
			ring.ring_index,
			&ring.block_hash,
		)
		.await?;
		let call_valid_from = chain.now().await?;
		let target = people.extrinsic_target(&self.services.extrinsics);
		let builder = target.extrinsics.build_mortal_extrinsic(target.genesis);
		let (builder, contexts) = match operation.action {
			HonourAction::Vote(direction) => {
				let (pallet, call) = BestowCallArgs::CALL;
				let args = BestowCallArgs::new(subject_id, point, direction, call_valid_from);
				let contexts = vec![subject_context(&subject_id), point_context(point)];
				(builder.with_call_args(pallet, call, args), contexts)
			},
			HonourAction::Clear => {
				let (pallet, call) = ClearCallArgs::CALL;
				let args = ClearCallArgs::new(point, call_valid_from);
				(builder.with_call_args(pallet, call, args), vec![point_context(point)])
			},
		};
		let extension =
			HonourAuthExtension { signer: &signer, ring: &ring, revision, contexts: &contexts };
		let extrinsic = builder
			.with_extension(extension)
			.build()
			.await
			.map_err(StatementAllowanceError::from)?;
		let record = HonourRecord {
			action: operation.action,
			point_alias: points[usize::from(point)].0,
			subject_alias,
		};
		ledger.register(&product, record, extrinsic).await.map_err(|error| match error {
			RegisterError::InProgress => HonourError::InProgress,
			RegisterError::Ledger(reason) => HonourError::HostFailure { reason },
		})
	}

	/// The status of the latest vote or clear of the calling product on the
	/// subject `query` names, once it differs from `query.last_seen`, or
	/// `last_seen` again after [`STATUS_WAIT`] without a change.
	pub async fn honour_status(
		&self,
		invocation: AccountInvocation<'_>,
		query: HonourStatusQuery,
	) -> Result<HostHonourStatusSubscribeItem, HonourError> {
		let subject = Subject::try_new(&query.subject).map_err(|_| HonourError::InvalidSubject)?;
		let product = calling_product(&invocation)?;
		let ledger = self.honour_ledger()?;
		let signer = self.personhood_signer(invocation.session).await?;
		let subject_alias =
			signer.alias(PersonhoodCollection::People, &subject_context(&subject.id()))?;
		let mut statuses = ledger.observe(&product, &subject_alias);
		let changed = async {
			while let Some(status) = statuses.next().await {
				let status = status.map_err(ledger_failure)?;
				if query.last_seen.as_ref() != Some(&status) {
					return Ok(status);
				}
			}
			Err(HonourError::HostFailure { reason: "the Honour ledger stopped".to_owned() })
		};
		let Some(last_seen) = query.last_seen.clone() else {
			return changed.await;
		};
		futures::select_biased! {
			status = changed.fuse() => status,
			() = futures_timer::Delay::new(STATUS_WAIT).fuse() => Ok(last_seen),
		}
	}

	fn honour_ledger(&self) -> Result<HonourLedger, HonourError> {
		self.services
			.durable_engine()
			.map(HonourLedger::new)
			.ok_or(HonourError::Unsupported)
	}
}

fn calling_product(invocation: &AccountInvocation<'_>) -> Result<ProductId, HonourError> {
	invocation.caller.product_id().cloned().ok_or_else(|| HonourError::HostFailure {
		reason: "the caller is not a product".to_owned(),
	})
}

fn ledger_failure(error: impl ToString) -> HonourError {
	HonourError::HostFailure { reason: error.to_string() }
}
