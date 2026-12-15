//! A product's view of its groups: the ledger's states as the RFC's
//! statuses.

use truapi::latest::{
	DurableGroup, DurableTransactionFailure, DurableTransactionState, DurableTransactionStatus,
	HostDurableGroupError,
};

use super::dao::KeyedState;
use crate::durable::{DurableTxFailureKind, DurableTxState, DurableTxStatus};

/// A product's id for the transactions it reads together, the `group` of a
/// transaction's name.
///
/// Unique per product, across chains.
pub type ProductTransactionGroupId = String;

/// The group whose transactions are `states`.
///
/// A group with no transactions does not exist.
pub fn durable_group(states: Vec<KeyedState>) -> Result<DurableGroup, HostDurableGroupError> {
	if states.is_empty() {
		return Err(HostDurableGroupError::GroupNotFound);
	}
	Ok(DurableGroup {
		transactions: states.into_iter().map(DurableTransactionState::from).collect(),
	})
}

impl From<KeyedState> for DurableTransactionState {
	fn from(keyed: KeyedState) -> Self {
		let KeyedState { key, state } = keyed;
		let attempts = product_attempts(&state);
		Self {
			key,
			status: state.status.into(),
			attempts,
			tx_hash: state.tx_hash.map(|hash| hash.0),
		}
	}
}

/// A presigned transaction is one attempt the policy never built.
fn product_attempts(state: &DurableTxState) -> u32 {
	match state.plan {
		Some(_) => state.attempts,
		None => 1,
	}
}

impl From<DurableTxStatus> for DurableTransactionStatus {
	fn from(status: DurableTxStatus) -> Self {
		match status {
			DurableTxStatus::PendingSubmission | DurableTxStatus::Pending => Self::Pending,
			DurableTxStatus::PendingSuccess { at } => {
				Self::InBestBlock { block_hash: at.hash.0, block_number: at.number }
			},
			DurableTxStatus::FinalizedSuccess { at } => Self::Finalized {
				block_hash: at.map(|block| block.hash.0),
				block_number: at.map(|block| block.number),
			},
			DurableTxStatus::Failure(kind) => Self::Failed(kind.into()),
		}
	}
}

impl From<DurableTxFailureKind> for DurableTransactionFailure {
	fn from(kind: DurableTxFailureKind) -> Self {
		match kind {
			DurableTxFailureKind::Expired => Self::Expired,
			DurableTxFailureKind::DispatchFailed => Self::DispatchFailed,
			DurableTxFailureKind::Rejected => Self::Rejected,
			DurableTxFailureKind::Abandoned => Self::Abandoned,
		}
	}
}

#[cfg(test)]
mod tests;
