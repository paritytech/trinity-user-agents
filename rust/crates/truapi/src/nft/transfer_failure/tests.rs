use super::TransferFailure;
use crate::durable::{DurableTxFailureKind, DurableTxStatus, GiveUpReason};

const ABANDONED: DurableTxStatus = DurableTxStatus::Failure(DurableTxFailureKind::Abandoned);

/// The status reads back exactly the cause the policy gave the transfer up
/// with.
#[test]
fn a_given_up_transfer_reports_the_reason_its_policy_gave() {
	let reason = GiveUpReason::from(TransferFailure::MovedByOtherParty);

	let failure = TransferFailure::of_failed_transfer(ABANDONED, Some(&reason));

	assert_eq!(failure, TransferFailure::MovedByOtherParty);
}

/// A transfer the policy did not give up, such as one a dependency failure
/// abandoned or one failed before reasons were stored, has no cause to
/// report.
#[test]
fn a_transfer_failed_without_a_reason_reports_other() {
	let expired = DurableTxStatus::Failure(DurableTxFailureKind::Expired);
	let reason = GiveUpReason::from(TransferFailure::TimedOut);

	let without_reason = TransferFailure::of_failed_transfer(ABANDONED, None);
	let unreadable = TransferFailure::of_failed_transfer(ABANDONED, Some(&GiveUpReason(vec![9])));
	let not_given_up = TransferFailure::of_failed_transfer(expired, Some(&reason));

	assert_eq!(without_reason, TransferFailure::Other);
	assert_eq!(unreadable, TransferFailure::Other);
	assert_eq!(not_given_up, TransferFailure::Other);
}
