//! A product's view of its groups: the ledger's states as the RFC's
//! statuses.

use truapi::latest::{
	DurableGroup, DurableTransactionFailure, DurableTransactionState, DurableTransactionStatus,
	HostDurableGroupError,
};

use super::dao::KeyedState;
use crate::durable::{DurableTxFailureKind, DurableTxState, DurableTxStatus};

/// The group whose transactions are `states`. A group with none does not
/// exist.
pub fn durable_group(states: Vec<KeyedState>) -> Result<DurableGroup, HostDurableGroupError> {
	if states.is_empty() {
		return Err(HostDurableGroupError::GroupNotFound);
	}
	Ok(DurableGroup { transactions: states.into_iter().map(transaction_state).collect() })
}

fn transaction_state(keyed: KeyedState) -> DurableTransactionState {
	let KeyedState { key, state } = keyed;
	DurableTransactionState {
		key,
		status: product_status(state.status),
		attempts: product_attempts(&state),
		tx_hash: state.tx_hash.map(|hash| hash.0),
	}
}

/// A presigned transaction is one attempt the policy never built.
fn product_attempts(state: &DurableTxState) -> u32 {
	match state.plan {
		Some(_) => state.attempts,
		None => 1,
	}
}

fn product_status(status: DurableTxStatus) -> DurableTransactionStatus {
	match status {
		DurableTxStatus::PendingSubmission | DurableTxStatus::Pending => {
			DurableTransactionStatus::Pending
		},
		DurableTxStatus::PendingSuccess { at } => DurableTransactionStatus::InBestBlock {
			block_hash: at.hash.0,
			block_number: at.number,
		},
		DurableTxStatus::FinalizedSuccess { at } => DurableTransactionStatus::Finalized {
			block_hash: at.map(|block| block.hash.0),
			block_number: at.map(|block| block.number),
		},
		DurableTxStatus::Failure(kind) => DurableTransactionStatus::Failed(product_failure(kind)),
	}
}

fn product_failure(kind: DurableTxFailureKind) -> DurableTransactionFailure {
	match kind {
		DurableTxFailureKind::Expired => DurableTransactionFailure::Expired,
		DurableTxFailureKind::DispatchFailed => DurableTransactionFailure::DispatchFailed,
		DurableTxFailureKind::Rejected => DurableTransactionFailure::Rejected,
		DurableTxFailureKind::Abandoned => DurableTransactionFailure::Abandoned,
	}
}

#[cfg(test)]
mod tests;
