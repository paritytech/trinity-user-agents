use super::TransferFailure;
use crate::durable::GiveUpReason;

/// A transfer the policy did not give up, such as one a dependency failure
/// abandoned or one failed before reasons were stored, has no cause to
/// report.
#[test]
fn a_transfer_failed_without_a_readable_reason_reports_other() {
	let without_reason = TransferFailure::from(&GiveUpReason::default());
	let unreadable = TransferFailure::from(&GiveUpReason(vec![9]));

	assert_eq!(without_reason, TransferFailure::Other);
	assert_eq!(unreadable, TransferFailure::Other);
}
