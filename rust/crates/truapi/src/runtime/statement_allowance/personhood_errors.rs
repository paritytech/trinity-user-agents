//! How personhood and membership failures reach statement allowance callers.

use super::{StatementAllowanceError, proof::ProofError, slot::SlotError};
use crate::runtime::{
	authority::AuthorityError,
	membership::{MembershipProofError, RingVrfSignerError},
	personhood::PersonhoodProofError,
};

impl From<RingVrfSignerError> for StatementAllowanceError {
	fn from(error: RingVrfSignerError) -> Self {
		match error {
			RingVrfSignerError::SessionEnded => Self::Authority(AuthorityError::Disconnected),
			RingVrfSignerError::Vrf(error) => ProofError::Vrf(error.to_string()).into(),
			RingVrfSignerError::InvalidProofLength { actual, expected } => {
				ProofError::InvalidProofLength { actual, expected }.into()
			},
		}
	}
}

impl From<MembershipProofError> for StatementAllowanceError {
	fn from(error: MembershipProofError) -> Self {
		match error {
			MembershipProofError::Signer(error) => error.into(),
			other => Self::Membership(other),
		}
	}
}

impl From<PersonhoodProofError> for StatementAllowanceError {
	fn from(error: PersonhoodProofError) -> Self {
		match error {
			PersonhoodProofError::NoKey { .. } => SlotError::NoCollectionMembership.into(),
			PersonhoodProofError::Membership(error) => error.into(),
		}
	}
}

#[cfg(test)]
mod tests;
