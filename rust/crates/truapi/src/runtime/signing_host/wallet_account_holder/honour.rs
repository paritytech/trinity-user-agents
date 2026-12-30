//! Honour votes and clears as the signed-in wallet session:
//! [`WalletAccountHolder::submit_honour`] and
//! [`WalletAccountHolder::read_honour_status`].

use crate::runtime::personhood::{PersonhoodCollection, PersonhoodProofError};
use core::time::Duration;

use tracing::warn;
use truapi::latest::{HonourAction, HonourSubject, HostHonourStatusSubscribeItem};

use super::WalletAccountHolder;
use crate::{
	chain::{ExtrinsicBuildError, StorageWatchError},
	chain_runtime::RuntimeFailureKind,
	host_internal::sso_messages::{HonourError, HonourOperation},
	platform::{HonourNotice, HonourReview, HonourSheet, UserConfirmationReview},
	runtime::{
		authority::{AccountHolder, AccountInvocation, ReviewPrompt, honour_caller},
		authority_cancellation_error,
		honour::{
			BESTOW_CALL, BestowCallArgs, CLEAR_CALL, ClearCallArgs, HONOUR_PALLET,
			HonourAuthExtension, HonourChain, HonourLedger, HonourRecord, HonourRuntime,
			RegisterError, UserPoints, point_context, subject_context, subject_id,
		},
		membership::{MembersReadError, MembershipProofError},
		statement_allowance::{StatementAllowanceError, rpc::RpcError},
	},
};

/// The longest a confirmed vote or clear takes from the confirmation until
/// its transaction is built. Status reads wait for it, so it stays under
/// their three-minute timeout.
pub const HONOUR_REGISTRATION_TIMEOUT: Duration = Duration::from_mins(2);

impl From<StatementAllowanceError> for HonourError {
	fn from(error: StatementAllowanceError) -> Self {
		warn!(%error, "Honour request failed before its submission");
		match error {
			StatementAllowanceError::Rpc(
				RpcError::Connect { .. } | RpcError::Request { .. } | RpcError::Hub(_),
			) => Self::Unreachable,
			StatementAllowanceError::Extrinsic(ExtrinsicBuildError::Chain(failure))
				if failure.kind() == RuntimeFailureKind::Unavailable =>
			{
				Self::Unreachable
			},
			StatementAllowanceError::Membership(MembershipProofError::Read(error)) => {
				people_read_failure(error)
			},
			StatementAllowanceError::Authority(error) => error.into(),
			error => Self::HostFailure { reason: error.to_string() },
		}
	}
}

/// What the product learns when the People members pallet could not be
/// read: that the chain is out of reach, or a reason that names no storage
/// key, since a key there holds the person's member key.
fn people_read_failure(error: MembersReadError) -> HonourError {
	match error {
		MembersReadError::Chain(StorageWatchError::Chain(failure))
			if failure.kind() == RuntimeFailureKind::Unavailable =>
		{
			HonourError::Unreachable
		},
		MembersReadError::PalletMissing { .. } |
		MembersReadError::RingNotFound { .. } |
		MembersReadError::IncompleteRing { .. } |
		MembersReadError::Chain(_) => {
			HonourError::HostFailure { reason: PEOPLE_MEMBERS_UNREADABLE.to_owned() }
		},
	}
}

/// The reason a product receives when the People members pallet could not be
/// read while the chain was reachable.
const PEOPLE_MEMBERS_UNREADABLE: &str = "the People chain's members pallet could not be read";

impl From<PersonhoodProofError> for HonourError {
	fn from(error: PersonhoodProofError) -> Self {
		StatementAllowanceError::from(error).into()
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
	/// Submits the vote or clear in `operation` with the session's
	/// full-personhood key, after `prompt` showed the user the sheet built
	/// from their points. Returns once the durable engine follows it.
	///
	/// Every error that depends on the user's votes or personhood comes after
	/// `prompt` showed a sheet stating it, so a product cannot probe them.
	/// Requests run one at a time, so two of them never pick the same point.
	pub async fn submit_honour(
		&self,
		invocation: AccountInvocation<'_>,
		operation: HonourOperation,
		prompt: &ReviewPrompt<'_>,
	) -> Result<(), HonourError> {
		let (subject, subject_id) = self.serve_subject(operation.subject)?;
		let product = honour_caller(&invocation)?;
		let people = self.services.statement_store.chain_client("Honour").await;
		let people = people.map_err(|error| {
			warn!(%error, "Honour could not open a People chain client");
			HonourError::Unreachable
		})?;
		let metadata = self.services.chain_context.get(&people).await?.metadata;
		let chain = HonourChain::new(people.rpc(), &metadata).ok_or(HonourError::Unsupported)?;
		let ledger = self.honour_ledger()?;
		let runtime = chain.pallet.runtime;
		if operation.action == HonourAction::Clear && runtime == HonourRuntime::WithoutClear {
			return Err(HonourError::Unsupported);
		}
		let personhood = self.personhood_prover(invocation.session).await?;
		let people_signer = personhood.signer(PersonhoodCollection::People)?;
		let alias = |context: [u8; 32]| {
			people_signer.alias(&context).map_err(StatementAllowanceError::from)
		};
		let subject_alias = alias(subject_context(&subject_id))?;
		let _one_at_a_time = self.honour_submissions.lock().await;
		// A call cancelled while queued behind another one's sheet stops here,
		// before it reads the user's rings and points.
		if let Some(reason) = invocation.call.cancel().reason() {
			return Err(authority_cancellation_error(invocation.call, reason).into());
		}
		let status = ledger.read_status(&product, &subject_alias).await.map_err(ledger_failure)?;
		if matches!(
			status,
			HostHonourStatusSubscribeItem::Pending { .. } |
				HostHonourStatusSubscribeItem::InBlock { .. }
		) {
			return Err(HonourError::InProgress);
		}

		let review = |sheet| {
			UserConfirmationReview::Honour(HonourReview {
				calling_product_id: product.clone(),
				subject: subject.clone(),
				action: operation.action,
				sheet,
			})
		};
		// The product receives a notice's reason only after the user acknowledges
		// it, so a host that declines without a sheet doesn't reveal the user's
		// Honour state.
		let notify = |reason: HonourNotice| async {
			prompt(review(HonourSheet::Notice { reason: reason.clone() })).await?;
			Err(HonourError::from(reason))
		};

		let memberships = personhood.memberships(&[PersonhoodCollection::People]).await?;
		let Some(membership) = memberships.first() else {
			return notify(HonourNotice::NotEligible).await;
		};
		let point_aliases = (0..=u8::MAX)
			.map(|point| alias(point_context(point)))
			.collect::<Result<Vec<_>, _>>()?;
		let point_infos = chain.read_points(&point_aliases).await?;
		let points = point_aliases.into_iter().zip(point_infos).collect::<Vec<_>>();
		let in_progress = ledger.read_in_progress().await.map_err(ledger_failure)?;
		let user = UserPoints {
			points: &points,
			in_progress: &in_progress,
			now: chain.read_now().await?,
			freeze: chain.pallet.point_freeze,
		};
		let choice = match operation.action {
			HonourAction::Vote(direction) => user.plan_vote(&subject_alias, direction, runtime),
			HonourAction::Clear => user.plan_clear(&subject_alias),
		};
		let choice = match choice {
			Ok(choice) => choice,
			Err(reason) => return notify(reason).await,
		};

		prompt(review(HonourSheet::Confirm { removal: choice.removal })).await?;
		let _registration = self.honour_registrations.lock().await;
		let point = choice.point;
		let extrinsic = async {
			self.require_current_session(invocation.session)?;
			let call_valid_from = chain.read_now().await?;
			let target = people.extrinsic_target(&self.services.extrinsics);
			let builder = target.extrinsics.build_mortal_extrinsic(target.genesis);
			let (builder, contexts) = match operation.action {
				HonourAction::Vote(direction) => {
					let args = BestowCallArgs::new(subject_id, point, direction, call_valid_from);
					let contexts = vec![subject_context(&subject_id), point_context(point)];
					(builder.with_call_args(HONOUR_PALLET, BESTOW_CALL, args), contexts)
				},
				HonourAction::Clear => {
					let args = ClearCallArgs::new(point, call_valid_from);
					let call = builder.with_call_args(HONOUR_PALLET, CLEAR_CALL, args);
					(call, vec![point_context(point)])
				},
			};
			let extension = HonourAuthExtension { membership, contexts: &contexts };
			let extrinsic = builder
				.with_extension(extension)
				.build()
				.await
				.map_err(StatementAllowanceError::from)?;
			Ok::<_, HonourError>(extrinsic)
		};
		let timeout = *self
			.honour_registration_timeout
			.lock()
			.expect("Honour registration timeout mutex poisoned");
		let Some(extrinsic) = crate::time::within(timeout, extrinsic).await else {
			warn!("Honour transaction was not built in time after the user's confirmation");
			return Err(HonourError::Unreachable);
		};
		let extrinsic = extrinsic?;
		// Outside the deadline: the engine commits a registration even when its
		// caller stops waiting, so a timeout here would report a cast vote as failed.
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

	/// The status of the latest vote or clear of the calling product on
	/// `subject`.
	pub async fn read_honour_status(
		&self,
		invocation: AccountInvocation<'_>,
		subject: HonourSubject,
	) -> Result<HostHonourStatusSubscribeItem, HonourError> {
		let (_, subject_id) = self.serve_subject(subject)?;
		let product = honour_caller(&invocation)?;
		let ledger = self.honour_ledger()?;
		let personhood = self.personhood_prover(invocation.session).await?;
		let people_signer = personhood.signer(PersonhoodCollection::People)?;
		let subject_alias = people_signer
			.alias(&subject_context(&subject_id))
			.map_err(StatementAllowanceError::from)?;
		let _registration = self.honour_registrations.lock().await;
		ledger.read_status(&product, &subject_alias).await.map_err(ledger_failure)
	}

	/// `subject` with each dotNS name under the id the stack serves it under,
	/// and its id on chain. Fails with `InvalidSubject` for a subject that
	/// breaks a rule of [`HonourSubject`].
	fn serve_subject(
		&self,
		subject: HonourSubject,
	) -> Result<(HonourSubject, [u8; 32]), HonourError> {
		let subject = self.serve(subject).map_err(|_| HonourError::InvalidSubject)?.into_inner();
		let subject_id = subject_id(&subject).ok_or(HonourError::InvalidSubject)?;
		Ok((subject, subject_id))
	}

	/// Replaces the time a confirmed vote or clear may take until its
	/// transaction is built.
	#[cfg(test)]
	pub fn set_honour_registration_timeout(&self, timeout: Duration) {
		*self
			.honour_registration_timeout
			.lock()
			.expect("Honour registration timeout mutex poisoned") = timeout;
	}

	fn honour_ledger(&self) -> Result<HonourLedger, HonourError> {
		self.services
			.durable_engine()
			.map(HonourLedger::new)
			.ok_or(HonourError::Unsupported)
	}
}

fn ledger_failure(error: impl ToString) -> HonourError {
	HonourError::HostFailure { reason: error.to_string() }
}

#[cfg(test)]
mod tests;
