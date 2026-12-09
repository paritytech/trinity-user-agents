use subxt::utils::H256;

use super::*;
use crate::{
	chain::HashAndNumber,
	durable::{DurableTxId, PolicyParams, SubmissionPlan},
};

fn keyed(status: DurableTxStatus, attempts: u32, plan: Option<SubmissionPlan>) -> KeyedState {
	let state = DurableTxState { id: DurableTxId(1), status, tx_hash: Some(H256([9; 32])), attempts, plan };
	KeyedState { key: "key".into(), state }
}

fn deferred(status: DurableTxStatus, attempts: u32) -> KeyedState {
	keyed(status, attempts, Some(SubmissionPlan { params: PolicyParams(vec![1]) }))
}

fn product_state(keyed: KeyedState) -> DurableTransactionState {
	durable_group(vec![keyed]).expect("one transaction makes a group").transactions.remove(0)
}

/// A group nobody registered into does not exist for the product.
#[test]
fn a_group_without_transactions_is_not_found() {
	assert_eq!(durable_group(vec![]), Err(HostDurableGroupError::GroupNotFound));
}

/// A product signed its transaction once, so it reads one attempt.
#[test]
fn a_presigned_transaction_reports_one_attempt() {
	let state = product_state(keyed(DurableTxStatus::Pending, 0, None));

	assert_eq!(state.attempts, 1);
}

/// A call reports the attempts the host built, and its latest hash.
#[test]
fn a_call_reports_the_attempts_its_policy_built() {
	let state = product_state(deferred(DurableTxStatus::Pending, 3));

	let expected = DurableTransactionState {
		key: "key".into(),
		status: DurableTransactionStatus::Pending,
		attempts: 3,
		tx_hash: Some([9; 32]),
	};
	assert_eq!(state, expected);
}

/// Products branch on these statuses, so each engine status maps to the
/// RFC's.
#[test]
fn engine_statuses_map_to_the_rfc_statuses() {
	let block = HashAndNumber { hash: H256([5; 32]), number: 42 };
	let statuses = [
		DurableTxStatus::PendingSubmission,
		DurableTxStatus::Pending,
		DurableTxStatus::PendingSuccess { at: block },
		DurableTxStatus::FinalizedSuccess { at: Some(block) },
		DurableTxStatus::FinalizedSuccess { at: None },
		DurableTxStatus::Failure(DurableTxFailureKind::Expired),
		DurableTxStatus::Failure(DurableTxFailureKind::DispatchFailed),
		DurableTxStatus::Failure(DurableTxFailureKind::Rejected),
		DurableTxStatus::Failure(DurableTxFailureKind::Abandoned),
	];

	let mapped: Vec<_> =
		statuses.into_iter().map(|status| product_state(deferred(status, 1)).status).collect();

	assert_eq!(
		mapped,
		vec![
			DurableTransactionStatus::Pending,
			DurableTransactionStatus::Pending,
			DurableTransactionStatus::InBestBlock { block_hash: [5; 32], block_number: 42 },
			DurableTransactionStatus::Finalized {
				block_hash: Some([5; 32]),
				block_number: Some(42),
			},
			DurableTransactionStatus::Finalized { block_hash: None, block_number: None },
			DurableTransactionStatus::Failed(DurableTransactionFailure::Expired),
			DurableTransactionStatus::Failed(DurableTransactionFailure::DispatchFailed),
			DurableTransactionStatus::Failed(DurableTransactionFailure::Rejected),
			DurableTransactionStatus::Failed(DurableTransactionFailure::Abandoned),
		]
	);
}
