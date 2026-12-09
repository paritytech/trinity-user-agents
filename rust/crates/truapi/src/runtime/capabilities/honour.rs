//! Product-facing Honour capability adapter.

use core::time::Duration;

use tracing::instrument;
use truapi::{
	CallContext, CallError, Subscription,
	api::Honour,
	latest::{
		self, HonourAction, HostHonourClearError as ClearError,
		HostHonourStatusSubscribeError as StatusError, HostHonourStatusSubscribeItem as Status,
		HostHonourVoteError as VoteError,
	},
	versioned::honour::{
		HostHonourClearError, HostHonourClearRequest, HostHonourClearResponse,
		HostHonourStatusSubscribeError, HostHonourStatusSubscribeItem,
		HostHonourStatusSubscribeRequest, HostHonourVoteError, HostHonourVoteRequest,
		HostHonourVoteResponse,
	},
};

use crate::{
	host_internal::sso_messages::{HonourError, HonourOperation, HonourStatusQuery},
	runtime::{AccountHolder, ProductRuntimeHost, versioning::version},
	stream_extensions::StreamExtensions,
};

// The holder answers with the current status instead of waiting for a change,
// so the adapter polls; a read made between a confirmation and its
// registration waits for the registration. On a paired host each query is a
// round trip to the phone, so a vote that waits only for finality is queried
// less often.

/// Wait before the next query while the vote or clear is not in a block.
#[cfg(not(test))]
const PENDING_POLL: Duration = Duration::from_secs(1);
/// Wait before the next query while the vote or clear waits for finality.
#[cfg(not(test))]
const IN_BLOCK_POLL: Duration = Duration::from_secs(6);
#[cfg(test)]
const PENDING_POLL: Duration = Duration::from_millis(1);
#[cfg(test)]
const IN_BLOCK_POLL: Duration = Duration::from_millis(1);

#[async_trait::async_trait]
impl<H: AccountHolder> Honour for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "honour.vote"))]
	async fn vote(
		&self,
		cx: &CallContext,
		request: HostHonourVoteRequest,
	) -> Result<HostHonourVoteResponse, CallError<HostHonourVoteError>> {
		version(request)
			.exec(|latest::HostHonourVoteRequest { subject, direction }| async move {
				let session = self.accounts.current_session().ok_or(CallError::Denied)?;
				let operation = HonourOperation { subject, action: HonourAction::Vote(direction) };
				self.accounts.honour(&session, cx, operation).await.map_err(vote_error)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "honour.clear"))]
	async fn clear(
		&self,
		cx: &CallContext,
		request: HostHonourClearRequest,
	) -> Result<HostHonourClearResponse, CallError<HostHonourClearError>> {
		version(request)
			.exec(|latest::HostHonourClearRequest { subject }| async move {
				let session = self.accounts.current_session().ok_or(CallError::Denied)?;
				let operation = HonourOperation { subject, action: HonourAction::Clear };
				self.accounts.honour(&session, cx, operation).await.map_err(clear_error)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "honour.status_subscribe"))]
	async fn status_subscribe(
		&self,
		cx: &CallContext,
		request: HostHonourStatusSubscribeRequest,
	) -> Subscription<HostHonourStatusSubscribeItem, CallError<HostHonourStatusSubscribeError>> {
		version(request)
			.exec(|latest::HostHonourStatusSubscribeRequest { subject }| async move {
				let Some(session) = self.accounts.current_session() else {
					return Subscription::interrupted(CallError::Denied);
				};
				let (accounts, cx) = (self.accounts.clone(), cx.clone());
				// The first query starts at once, every later one a poll interval
				// after the previous answer.
				let polls = futures::stream::unfold(None, move |delay| {
					let (accounts, session, cx) = (accounts.clone(), session.clone(), cx.clone());
					let query = HonourStatusQuery { subject: subject.clone() };
					async move {
						if let Some(delay) = delay {
							futures_timer::Delay::new(delay).await;
						}
						let status = accounts.honour_status(&session, &cx, query).await;
						let next = match &status {
							Ok(Status::InBlock { .. }) => IN_BLOCK_POLL,
							_ => PENDING_POLL,
						};
						Some((status.map_err(status_error), Some(next)))
					}
				});
				let statuses = polls
					.distinct_until_changed()
					.take_until_inclusive(|status| status.as_ref().map_or(true, is_final));
				Subscription::new(statuses)
			})
			.await
	}
}

/// Whether `status` changes only after a new vote or clear, which ends the
/// subscription.
fn is_final(status: &Status) -> bool {
	matches!(status, Status::None | Status::Done { .. } | Status::Failed { .. })
}

/// `error` as a framework error, when no domain error of the method states
/// it.
fn framework_error<D>(error: HonourError) -> CallError<D> {
	match error {
		HonourError::Unsupported => CallError::Unsupported,
		HonourError::HostFailure { reason } => CallError::HostFailure { reason },
		error => CallError::HostFailure { reason: error.to_string() },
	}
}

fn vote_error(error: HonourError) -> CallError<VoteError> {
	CallError::Domain(match error {
		HonourError::InvalidSubject => VoteError::InvalidSubject,
		HonourError::InProgress => VoteError::InProgress,
		HonourError::Declined => VoteError::Declined,
		HonourError::AlreadyVoted => VoteError::AlreadyVoted,
		HonourError::ChangeTooSoon { available_at } => VoteError::ChangeTooSoon { available_at },
		HonourError::NoPointAvailable { available_at } => {
			VoteError::NoPointAvailable { available_at }
		},
		HonourError::NotEligible => VoteError::NotEligible,
		HonourError::Unreachable => VoteError::Unreachable,
		error => return framework_error(error),
	})
}

fn clear_error(error: HonourError) -> CallError<ClearError> {
	CallError::Domain(match error {
		HonourError::InvalidSubject => ClearError::InvalidSubject,
		HonourError::InProgress => ClearError::InProgress,
		HonourError::Declined => ClearError::Declined,
		HonourError::NotVoted => ClearError::NotVoted,
		HonourError::ClearTooSoon { available_at } => ClearError::ClearTooSoon { available_at },
		HonourError::NotEligible => ClearError::NotEligible,
		HonourError::Unreachable => ClearError::Unreachable,
		error => return framework_error(error),
	})
}

fn status_error(error: HonourError) -> CallError<StatusError> {
	match error {
		HonourError::InvalidSubject => CallError::Domain(StatusError::InvalidSubject),
		error => framework_error(error),
	}
}
